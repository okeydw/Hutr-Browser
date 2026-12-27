require "minitest/autorun"
require "webrick"
require_relative "../lib/hutr"

class HutrClientTest < Minitest::Test
  def test_validation_and_calls
    token = "a" * 64
    assert_raises(ArgumentError) { Hutr::Client.new("http://10.0.0.1:47777", token) }

    server = WEBrick::HTTPServer.new(Port: 0, BindAddress: "127.0.0.1", Logger: WEBrick::Log.new(File::NULL), AccessLog: [])
    server.mount_proc "/api/v1" do |req, res|
      raise "bad auth" unless req["Authorization"] == "Bearer #{token}"
      payload = JSON.parse(req.body)
      res["Content-Type"] = "application/json"
      res.body = case payload["method"]
                 when "list_profiles" then JSON.generate(profiles: [{ id: "p1", name: "Ruby" }])
                 when "quick_create_profile" then JSON.generate(id: "p2")
                 else JSON.generate(ok: true)
                 end
    end
    thread = Thread.new { server.start }
    begin
      port = server.config[:Port]
      client = Hutr::Client.new("http://127.0.0.1:#{port}", token)
      assert_equal "Ruby", client.list_profiles.first["name"]
      assert_equal "p2", client.quick_create_profile(os: "android", browser: "chrome")
    ensure
      server.shutdown
      thread.join
    end
  end
end
