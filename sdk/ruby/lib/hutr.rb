require "json"
require "net/http"
require "open3"
require "uri"

module Hutr
  class Error < StandardError
    attr_reader :status

    def initialize(message, status = nil)
      super(message)
      @status = status
    end
  end

  TOKEN_RE = /\A[0-9a-f]{64}\z/
  LOOPBACK_RE = %r{\Ahttp://127\.0\.0\.1:([1-9][0-9]{0,4})/?\z}
  STARTUP_RE = %r{\AHutr Browser: (http://127\.0\.0\.1:[0-9]{1,5})/#([0-9a-f]{64})\z}

  class Client
    attr_reader :origin

    def initialize(origin, token, allow_remote: false)
      raise ArgumentError, "Token must be 64 lowercase hex characters" unless TOKEN_RE.match?(token.to_s)

      clean = origin.to_s.strip.sub(%r{/+\z}, "")
      if allow_remote
        uri = URI.parse(clean)
        unless %w[http https].include?(uri.scheme) && uri.host &&
               (uri.path.nil? || uri.path.empty? || uri.path == "/") &&
               uri.query.nil? && uri.fragment.nil? && uri.userinfo.nil?
          raise ArgumentError, "Origin must be http(s)://host[:port]"
        end
        @uri = uri
        @origin = "#{uri.scheme}://#{uri.host}:#{uri.port}"
      else
        match = LOOPBACK_RE.match(clean)
        raise ArgumentError, "Origin must be http://127.0.0.1:<port>" unless match && match[1].to_i <= 65_535
        @uri = URI.parse(clean)
        @origin = clean
      end
      @token = token
      @stdin = nil
      @wait_thr = nil
    end

    def self.from_env(allow_remote: nil)
      remote = allow_remote.nil? ? ENV["HUTR_ALLOW_REMOTE"] == "1" : allow_remote
      new(ENV.fetch("HUTR_ORIGIN"), ENV.fetch("HUTR_TOKEN"), allow_remote: remote)
    end

    def self.launch(executable, data_dir: nil, headless: true, launcher: false)
      raise ArgumentError, "Cannot combine launcher: true with headless: true" if launcher && headless

      env = ENV.to_h.reject { |k, _| %w[HUTR_TOKEN HUTR_ORIGIN HUTR_PORT HUTR_HEADLESS].include?(k) }
      env["HUTR_PORT"] = "0"
      env["HUTR_HEADLESS"] = headless ? "1" : "0"
      env["HUTR_DATA_DIR"] = File.expand_path(data_dir) if data_dir
      args = [executable, "--serve-stdio"]
      args << "--with-launcher" if launcher
      stdin, stdout, wait_thr = Open3.popen2(env, *args)
      line = stdout.gets&.strip
      match = STARTUP_RE.match(line.to_s)
      unless match
        stdin.close
        Process.kill("TERM", wait_thr.pid) rescue nil
        raise Error, "Unexpected Hutr startup output"
      end
      client = new(match[1], match[2])
      client.instance_variable_set(:@stdin, stdin)
      client.instance_variable_set(:@wait_thr, wait_thr)
      if block_given?
        begin
          yield client
        ensure
          client.close
        end
      else
        client
      end
    end

    def close
      @token = nil
      if @stdin
        @stdin.close unless @stdin.closed?
        @stdin = nil
      end
      if @wait_thr
        @wait_thr.value
        @wait_thr = nil
      end
    end

    def call(method, **params)
      raise Error, "Hutr client is closed" unless @token

      http = Net::HTTP.new(@uri.host, @uri.port)
      http.use_ssl = @uri.scheme == "https"
      http.read_timeout = 180
      req = Net::HTTP::Post.new("/api/v1")
      req["Authorization"] = "Bearer #{@token}"
      req["Content-Type"] = "application/json"
      req.body = JSON.generate({ method: method.to_s.strip }.merge(params))
      res = http.request(req)
      code = res.code.to_i
      raise Error.new("Unexpected redirect from Hutr API", code) if (300..399).cover?(code)
      raise Error.new("Unauthorized access to Hutr API", code) if [401, 403].include?(code)

      data = JSON.parse(res.body)
      if code >= 400
        raise Error.new(data["error"] || "Hutr API error", code)
      end
      data
    end

    def list_profiles
      call("list_profiles")["profiles"]
    end

    def create_profile(name, runtime: "local", preset_id: nil)
      call("save", entity: "profile", value: { name: name, presetId: preset_id, settings: { runtime: runtime } })["id"]
    end

    def quick_create_profile(name: nil, browser: nil, os: nil, folder: nil, disposable: false)
      call("quick_create_profile", spec: { name: name, browser: browser, os: os, folder: folder, disposable: disposable })["id"]
    end

    def duplicate_profile(id)
      call("duplicate_profile", id: id)["id"]
    end

    def delete_profile(id, wipe_disk: false)
      call("delete_profile", id: id, wipeDisk: wipe_disk)
    end

    def start_profile(id, headless: nil)
      params = { id: id }
      params[:headless] = headless unless headless.nil?
      call("start", **params)
    end

    def stop_profile(id)
      call("stop", id: id)
    end

    def list_presets
      call("list_presets")["presets"]
    end

    def create_preset(name, changes: {})
      call("create_preset", name: name, changes: changes)["id"]
    end

    def get_cookies(id)
      call("get_cookies", id: id)["cookies"]
    end

    def import_cookies_text(id, text)
      call("import_cookies_text", id: id, text: text)["imported"]
    end

    def export_cookies(id, format: "json")
      call("export_cookies", id: id, format: format)["data"]
    end

    def clear_cookies(id)
      call("clear_cookies", id: id)
    end

    def cookie_robot(id, urls, dwell_secs: 4, headless: false, close_after: false)
      call("cookie_robot", id: id, spec: { urls: urls, dwellSecs: dwell_secs, headless: headless, closeAfter: close_after })
    end

    def list_tabs(id)
      call("list_tabs", id: id)["tabs"]
    end

    def open_tab(id, url = nil, background: false)
      call("open_tab", id: id, url: url, background: background)
    end

    def activate_tab(id, tab)
      call("activate_tab", id: id, tab: tab)
    end

    def close_tab(id, tab)
      call("close_tab", id: id, tab: tab)
    end

    def execute(id, step, tab: nil)
      call("execute", id: id, tab: tab, step: step)
    end

    def move_cursor(id, selector: nil, x: nil, y: nil, click: false, scroll_y: 0, show_cursor: nil, tab: nil)
      call("move_cursor", id: id, spec: { selector: selector, x: x, y: y, click: click, scrollY: scroll_y, showCursor: show_cursor, tab: tab })
    end

    def cdp_call(id, cdp_method, params: {}, tab: nil)
      raise ArgumentError, "cdp_method must be in Domain.method format" unless cdp_method.to_s.include?(".")

      call("cdp_call", id: id, tab: tab, cdpMethod: cdp_method.to_s.strip, params: params)
    end

    def save_scenario(name, steps)
      call("save", entity: "scenario", value: { name: name, steps: steps })["id"]
    end

    def run_scenario(id, scenario_id, tab: nil, inputs: {})
      call("run", id: id, scenario: scenario_id, tab: tab, inputs: inputs)["id"]
    end

    def get_run(id, wait_ms: 0)
      call("get_run", id: id, waitMs: wait_ms)
    end

    def check_proxy(id)
      call("check_proxy", id: id)
    end

    def probe_proxy_ip(id)
      call("probe_proxy_ip", id: id)
    end

    def journal(filter: {})
      call("journal", filter: filter)
    end
  end
end
