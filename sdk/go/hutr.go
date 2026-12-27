package hutr

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"regexp"
	"strings"
	"time"
)

var (
	tokenRE    = regexp.MustCompile(`^[0-9a-f]{64}$`)
	startupRE  = regexp.MustCompile(`^Hutr Browser: (http://127\.0\.0\.1:[0-9]{1,5})/#([0-9a-f]{64})$`)
	loopbackRE = regexp.MustCompile(`^http://127\.0\.0\.1:([1-9][0-9]{0,4})/?$`)
)

type APIError struct {
	Status  int
	Message string
}

func (e *APIError) Error() string {
	return e.Message
}

type ClientOptions struct {
	AllowRemote bool
	HTTPClient  *http.Client
}

type LaunchOptions struct {
	DataDir  string
	Headless bool
	Launcher bool
	Timeout  time.Duration
}

type QuickProfileSpec struct {
	Name       string `json:"name,omitempty"`
	Browser    string `json:"browser,omitempty"`
	OS         string `json:"os,omitempty"`
	Folder     string `json:"folder,omitempty"`
	Disposable bool   `json:"disposable,omitempty"`
}

type CookieRobotSpec struct {
	URLs       []string `json:"urls"`
	DwellSecs  int      `json:"dwellSecs,omitempty"`
	Headless   bool     `json:"headless,omitempty"`
	CloseAfter bool     `json:"closeAfter,omitempty"`
}

type CursorMoveSpec struct {
	Selector   string   `json:"selector,omitempty"`
	X          *float64 `json:"x,omitempty"`
	Y          *float64 `json:"y,omitempty"`
	FromX      *float64 `json:"fromX,omitempty"`
	FromY      *float64 `json:"fromY,omitempty"`
	DurationMs *int     `json:"durationMs,omitempty"`
	Click      bool     `json:"click,omitempty"`
	ScrollY    int      `json:"scrollY,omitempty"`
	ShowCursor *bool    `json:"showCursor,omitempty"`
	Tab        string   `json:"tab,omitempty"`
}

type Client struct {
	origin string
	token  string
	http   *http.Client
	cmd    *exec.Cmd
	stdin  io.WriteCloser
}

func NewClient(origin, token string, opts *ClientOptions) (*Client, error) {
	if !tokenRE.MatchString(token) {
		return nil, errors.New("token must be 64 lowercase hex characters")
	}
	allowRemote := opts != nil && opts.AllowRemote
	clean := strings.TrimRight(strings.TrimSpace(origin), "/")
	if allowRemote {
		u, err := url.Parse(clean)
		if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" ||
			(u.Path != "" && u.Path != "/") || u.RawQuery != "" || u.Fragment != "" || u.User != nil {
			return nil, errors.New("origin must be http(s)://host[:port]")
		}
		clean = u.Scheme + "://" + u.Host
	} else {
		if !loopbackRE.MatchString(clean) {
			return nil, errors.New("origin must be http://127.0.0.1:<port>")
		}
	}
	hc := &http.Client{
		Timeout: 180 * time.Second,
		CheckRedirect: func(_ *http.Request, _ []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
	if opts != nil && opts.HTTPClient != nil {
		hc = opts.HTTPClient
	}
	return &Client{origin: clean, token: token, http: hc}, nil
}

func FromEnv() (*Client, error) {
	return NewClient(os.Getenv("HUTR_ORIGIN"), os.Getenv("HUTR_TOKEN"), &ClientOptions{
		AllowRemote: os.Getenv("HUTR_ALLOW_REMOTE") == "1",
	})
}

func Launch(executable string, opts LaunchOptions) (*Client, error) {
	if opts.Launcher && opts.Headless {
		return nil, errors.New("cannot combine Launcher and Headless")
	}
	timeout := opts.Timeout
	if timeout <= 0 {
		timeout = 90 * time.Second
	}
	args := []string{"--serve-stdio"}
	if opts.Launcher {
		args = append(args, "--with-launcher")
	}
	cmd := exec.Command(executable, args...)
	env := make([]string, 0, len(os.Environ())+3)
	for _, entry := range os.Environ() {
		if strings.HasPrefix(entry, "HUTR_TOKEN=") || strings.HasPrefix(entry, "HUTR_ORIGIN=") ||
			strings.HasPrefix(entry, "HUTR_PORT=") || strings.HasPrefix(entry, "HUTR_HEADLESS=") {
			continue
		}
		env = append(env, entry)
	}
	headless := "0"
	if opts.Headless {
		headless = "1"
	}
	env = append(env, "HUTR_PORT=0", "HUTR_HEADLESS="+headless)
	if opts.DataDir != "" {
		env = append(env, "HUTR_DATA_DIR="+opts.DataDir)
	}
	cmd.Env = env
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		_ = stdin.Close()
		return nil, err
	}
	if err := cmd.Start(); err != nil {
		_ = stdin.Close()
		return nil, err
	}
	type startup struct {
		line string
		err  error
	}
	ch := make(chan startup, 1)
	go func() {
		reader := bufio.NewReader(stdout)
		line, readErr := reader.ReadString('\n')
		ch <- startup{line: strings.TrimSpace(line), err: readErr}
	}()
	select {
	case res := <-ch:
		if res.err != nil {
			_ = cmd.Process.Kill()
			return nil, res.err
		}
		match := startupRE.FindStringSubmatch(res.line)
		if match == nil {
			_ = cmd.Process.Kill()
			return nil, errors.New("unexpected Hutr startup output")
		}
		c, err := NewClient(match[1], match[2], nil)
		if err != nil {
			_ = cmd.Process.Kill()
			return nil, err
		}
		c.cmd = cmd
		c.stdin = stdin
		return c, nil
	case <-time.After(timeout):
		_ = cmd.Process.Kill()
		return nil, errors.New("Hutr did not report API endpoint in time")
	}
}

func (c *Client) Close() error {
	c.token = ""
	if c.stdin != nil {
		_ = c.stdin.Close()
		c.stdin = nil
	}
	if c.cmd != nil {
		err := c.cmd.Wait()
		c.cmd = nil
		return err
	}
	return nil
}

func (c *Client) Call(ctx context.Context, method string, params map[string]any, out any) error {
	if c.token == "" {
		return errors.New("Hutr client is closed")
	}
	if strings.TrimSpace(method) == "" {
		return errors.New("method is required")
	}
	payload := map[string]any{"method": strings.TrimSpace(method)}
	for k, v := range params {
		payload[k] = v
	}
	body, err := json.Marshal(payload)
	if err != nil {
		return err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.origin+"/api/v1", bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+c.token)
	req.Header.Set("Content-Type", "application/json")
	resp, err := c.http.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	data, err := io.ReadAll(resp.Body)
	if err != nil {
		return err
	}
	if resp.StatusCode >= 300 && resp.StatusCode < 400 {
		return &APIError{Status: resp.StatusCode, Message: "unexpected redirect from Hutr API"}
	}
	if resp.StatusCode == http.StatusUnauthorized || resp.StatusCode == http.StatusForbidden {
		return &APIError{Status: resp.StatusCode, Message: "unauthorized"}
	}
	if resp.StatusCode >= 400 {
		var errBody struct {
			Error string `json:"error"`
		}
		_ = json.Unmarshal(data, &errBody)
		if errBody.Error == "" {
			errBody.Error = fmt.Sprintf("Hutr API returned HTTP %d", resp.StatusCode)
		}
		return &APIError{Status: resp.StatusCode, Message: errBody.Error}
	}
	if out != nil {
		return json.Unmarshal(data, out)
	}
	return nil
}

func (c *Client) ListProfiles(ctx context.Context) ([]map[string]any, error) {
	var res struct {
		Profiles []map[string]any `json:"profiles"`
	}
	err := c.Call(ctx, "list_profiles", nil, &res)
	return res.Profiles, err
}

func (c *Client) CreateProfile(ctx context.Context, name, runtime string, presetID string) (string, error) {
	if runtime == "" {
		runtime = "local"
	}
	value := map[string]any{"name": name, "settings": map[string]any{"runtime": runtime}}
	if presetID != "" {
		value["presetId"] = presetID
	}
	var res struct {
		ID string `json:"id"`
	}
	err := c.Call(ctx, "save", map[string]any{"entity": "profile", "value": value}, &res)
	return res.ID, err
}

func (c *Client) QuickCreateProfile(ctx context.Context, spec QuickProfileSpec) (string, error) {
	var res struct {
		ID string `json:"id"`
	}
	err := c.Call(ctx, "quick_create_profile", map[string]any{"spec": spec}, &res)
	return res.ID, err
}

func (c *Client) DuplicateProfile(ctx context.Context, id string) (string, error) {
	var res struct {
		ID string `json:"id"`
	}
	err := c.Call(ctx, "duplicate_profile", map[string]any{"id": id}, &res)
	return res.ID, err
}

func (c *Client) DeleteProfile(ctx context.Context, id string, wipeDisk bool) error {
	return c.Call(ctx, "delete_profile", map[string]any{"id": id, "wipeDisk": wipeDisk}, nil)
}

func (c *Client) StartProfile(ctx context.Context, id string, headless *bool) (map[string]any, error) {
	params := map[string]any{"id": id}
	if headless != nil {
		params["headless"] = *headless
	}
	var res map[string]any
	err := c.Call(ctx, "start", params, &res)
	return res, err
}

func (c *Client) StopProfile(ctx context.Context, id string) (map[string]any, error) {
	var res map[string]any
	err := c.Call(ctx, "stop", map[string]any{"id": id}, &res)
	return res, err
}

func (c *Client) ListPresets(ctx context.Context) ([]map[string]any, error) {
	var res struct {
		Presets []map[string]any `json:"presets"`
	}
	err := c.Call(ctx, "list_presets", nil, &res)
	return res.Presets, err
}

func (c *Client) CreatePreset(ctx context.Context, name string, changes map[string]any) (string, error) {
	if changes == nil {
		changes = map[string]any{}
	}
	var res struct {
		ID string `json:"id"`
	}
	err := c.Call(ctx, "create_preset", map[string]any{"name": name, "changes": changes}, &res)
	return res.ID, err
}

func (c *Client) GetCookies(ctx context.Context, id string) ([]map[string]any, error) {
	var res struct {
		Cookies []map[string]any `json:"cookies"`
	}
	err := c.Call(ctx, "get_cookies", map[string]any{"id": id}, &res)
	return res.Cookies, err
}

func (c *Client) ImportCookiesText(ctx context.Context, id, text string) (int, error) {
	var res struct {
		Imported int `json:"imported"`
	}
	err := c.Call(ctx, "import_cookies_text", map[string]any{"id": id, "text": text}, &res)
	return res.Imported, err
}

func (c *Client) ExportCookies(ctx context.Context, id, format string) (string, error) {
	if format == "" {
		format = "json"
	}
	var res struct {
		Data string `json:"data"`
	}
	err := c.Call(ctx, "export_cookies", map[string]any{"id": id, "format": format}, &res)
	return res.Data, err
}

func (c *Client) ClearCookies(ctx context.Context, id string) error {
	return c.Call(ctx, "clear_cookies", map[string]any{"id": id}, nil)
}

func (c *Client) CookieRobot(ctx context.Context, id string, spec CookieRobotSpec) (map[string]any, error) {
	var res map[string]any
	err := c.Call(ctx, "cookie_robot", map[string]any{"id": id, "spec": spec}, &res)
	return res, err
}

func (c *Client) ListTabs(ctx context.Context, id string) ([]map[string]any, error) {
	var res struct {
		Tabs []map[string]any `json:"tabs"`
	}
	err := c.Call(ctx, "list_tabs", map[string]any{"id": id}, &res)
	return res.Tabs, err
}

func (c *Client) OpenTab(ctx context.Context, id, targetURL string, background bool) (map[string]any, error) {
	params := map[string]any{"id": id, "background": background}
	if targetURL != "" {
		params["url"] = targetURL
	}
	var res map[string]any
	err := c.Call(ctx, "open_tab", params, &res)
	return res, err
}

func (c *Client) ActivateTab(ctx context.Context, id, tab string) (map[string]any, error) {
	var res map[string]any
	err := c.Call(ctx, "activate_tab", map[string]any{"id": id, "tab": tab}, &res)
	return res, err
}

func (c *Client) CloseTab(ctx context.Context, id, tab string) (map[string]any, error) {
	var res map[string]any
	err := c.Call(ctx, "close_tab", map[string]any{"id": id, "tab": tab}, &res)
	return res, err
}

func (c *Client) Execute(ctx context.Context, id, tab string, step map[string]any) (any, error) {
	params := map[string]any{"id": id, "step": step}
	if tab != "" {
		params["tab"] = tab
	}
	var res any
	err := c.Call(ctx, "execute", params, &res)
	return res, err
}

func (c *Client) MoveCursor(ctx context.Context, id string, spec CursorMoveSpec) (map[string]any, error) {
	var res map[string]any
	err := c.Call(ctx, "move_cursor", map[string]any{"id": id, "spec": spec}, &res)
	return res, err
}

func (c *Client) CdpCall(ctx context.Context, id, tab, cdpMethod string, params map[string]any) (any, error) {
	if !strings.Contains(cdpMethod, ".") {
		return nil, errors.New("cdpMethod must be in Domain.method format")
	}
	if params == nil {
		params = map[string]any{}
	}
	req := map[string]any{"id": id, "cdpMethod": strings.TrimSpace(cdpMethod), "params": params}
	if tab != "" {
		req["tab"] = tab
	}
	var res any
	err := c.Call(ctx, "cdp_call", req, &res)
	return res, err
}

func (c *Client) SaveScenario(ctx context.Context, name string, steps []map[string]any) (string, error) {
	var res struct {
		ID string `json:"id"`
	}
	err := c.Call(ctx, "save", map[string]any{"entity": "scenario", "value": map[string]any{"name": name, "steps": steps}}, &res)
	return res.ID, err
}

func (c *Client) RunScenario(ctx context.Context, id, scenario, tab string, inputs map[string]string) (string, error) {
	if inputs == nil {
		inputs = map[string]string{}
	}
	params := map[string]any{"id": id, "scenario": scenario, "inputs": inputs}
	if tab != "" {
		params["tab"] = tab
	}
	var res struct {
		ID string `json:"id"`
	}
	err := c.Call(ctx, "run", params, &res)
	return res.ID, err
}

func (c *Client) GetRun(ctx context.Context, id string, waitMs int) (map[string]any, error) {
	var res map[string]any
	err := c.Call(ctx, "get_run", map[string]any{"id": id, "waitMs": waitMs}, &res)
	return res, err
}

func (c *Client) CheckProxy(ctx context.Context, id string) (map[string]any, error) {
	var res map[string]any
	err := c.Call(ctx, "check_proxy", map[string]any{"id": id}, &res)
	return res, err
}

func (c *Client) ProbeProxyIP(ctx context.Context, id string) (map[string]any, error) {
	var res map[string]any
	err := c.Call(ctx, "probe_proxy_ip", map[string]any{"id": id}, &res)
	return res, err
}

func (c *Client) Journal(ctx context.Context, filter map[string]any) (map[string]any, error) {
	if filter == nil {
		filter = map[string]any{}
	}
	var res map[string]any
	err := c.Call(ctx, "journal", map[string]any{"filter": filter}, &res)
	return res, err
}
