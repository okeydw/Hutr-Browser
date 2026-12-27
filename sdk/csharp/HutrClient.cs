using System.Diagnostics;
using System.Net;
using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using System.Text.RegularExpressions;

namespace Hutr.Sdk;

public sealed class HutrException(string message, int? statusCode = null) : Exception(message)
{
    public int? StatusCode { get; } = statusCode;
}

public sealed record QuickProfileSpec(
    [property: JsonPropertyName("name")] string? Name = null,
    [property: JsonPropertyName("browser")] string? Browser = null,
    [property: JsonPropertyName("os")] string? Os = null,
    [property: JsonPropertyName("folder")] string? Folder = null,
    [property: JsonPropertyName("disposable")] bool Disposable = false
);

public sealed record CookieRobotSpec(
    [property: JsonPropertyName("urls")] IReadOnlyList<string> Urls,
    [property: JsonPropertyName("dwellSecs")] int DwellSecs = 4,
    [property: JsonPropertyName("headless")] bool Headless = false,
    [property: JsonPropertyName("closeAfter")] bool CloseAfter = false
);

public sealed record CursorMoveSpec(
    [property: JsonPropertyName("selector")] string? Selector = null,
    [property: JsonPropertyName("x")] double? X = null,
    [property: JsonPropertyName("y")] double? Y = null,
    [property: JsonPropertyName("fromX")] double? FromX = null,
    [property: JsonPropertyName("fromY")] double? FromY = null,
    [property: JsonPropertyName("durationMs")] int? DurationMs = null,
    [property: JsonPropertyName("click")] bool Click = false,
    [property: JsonPropertyName("scrollY")] int ScrollY = 0,
    [property: JsonPropertyName("showCursor")] bool? ShowCursor = null,
    [property: JsonPropertyName("tab")] string? Tab = null
);

public sealed partial class HutrClient : IDisposable
{
    private readonly HttpClient _http;
    private readonly string _origin;
    private string? _token;
    private Process? _process;

    [GeneratedRegex("^[0-9a-f]{64}$")]
    private static partial Regex TokenRegex();

    [GeneratedRegex(@"^http://127\.0\.0\.1:([1-9][0-9]{0,4})/?$")]
    private static partial Regex LoopbackRegex();

    [GeneratedRegex(@"^Hutr Browser: (http://127\.0\.0\.1:[0-9]{1,5})/#([0-9a-f]{64})$")]
    private static partial Regex StartupRegex();

    public HutrClient(string origin, string token, bool allowRemote = false, HttpClient? httpClient = null)
    {
        if (!TokenRegex().IsMatch(token))
        {
            throw new ArgumentException("Token must be 64 lowercase hex characters.", nameof(token));
        }

        var trimmed = origin.Trim().TrimEnd('/');
        if (allowRemote)
        {
            if (!Uri.TryCreate(trimmed, UriKind.Absolute, out var uri) ||
                (uri.Scheme != "http" && uri.Scheme != "https") ||
                string.IsNullOrEmpty(uri.Host) ||
                (uri.AbsolutePath != "/" && uri.AbsolutePath.Length > 0) ||
                !string.IsNullOrEmpty(uri.Query) ||
                !string.IsNullOrEmpty(uri.Fragment) ||
                !string.IsNullOrEmpty(uri.UserInfo))
            {
                throw new ArgumentException("Origin must be http(s)://host[:port].", nameof(origin));
            }
            _origin = uri.GetLeftPart(UriPartial.Authority);
        }
        else
        {
            var match = LoopbackRegex().Match(trimmed);
            if (!match.Success || int.Parse(match.Groups[1].Value) > 65535)
            {
                throw new ArgumentException("Origin must be http://127.0.0.1:<port>.", nameof(origin));
            }
            _origin = trimmed;
        }

        _token = token;
        _http = httpClient ?? new HttpClient(new HttpClientHandler { AllowAutoRedirect = false })
        {
            Timeout = TimeSpan.FromSeconds(180)
        };
    }

    public static HutrClient FromEnv(bool? allowRemote = null)
    {
        var origin = Environment.GetEnvironmentVariable("HUTR_ORIGIN")
            ?? throw new InvalidOperationException("HUTR_ORIGIN is not set.");
        var token = Environment.GetEnvironmentVariable("HUTR_TOKEN")
            ?? throw new InvalidOperationException("HUTR_TOKEN is not set.");
        var remote = allowRemote ?? Environment.GetEnvironmentVariable("HUTR_ALLOW_REMOTE") == "1";
        return new HutrClient(origin, token, remote);
    }

    public static async Task<HutrClient> LaunchAsync(
        string executable,
        string? dataDir = null,
        bool headless = true,
        bool launcher = false,
        CancellationToken cancellationToken = default)
    {
        if (launcher && headless)
        {
            throw new ArgumentException("Cannot combine launcher=true with headless=true.");
        }

        var psi = new ProcessStartInfo(executable)
        {
            RedirectStandardInput = true,
            RedirectStandardOutput = true,
            UseShellExecute = false,
            CreateNoWindow = true
        };
        psi.ArgumentList.Add("--serve-stdio");
        if (launcher) psi.ArgumentList.Add("--with-launcher");
        psi.Environment.Remove("HUTR_TOKEN");
        psi.Environment.Remove("HUTR_ORIGIN");
        psi.Environment["HUTR_PORT"] = "0";
        psi.Environment["HUTR_HEADLESS"] = headless ? "1" : "0";
        if (!string.IsNullOrWhiteSpace(dataDir))
        {
            psi.Environment["HUTR_DATA_DIR"] = Path.GetFullPath(dataDir);
        }

        var process = Process.Start(psi) ?? throw new HutrException("Failed to start Hutr process.");
        using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeoutCts.CancelAfter(TimeSpan.FromSeconds(90));
        var line = await process.StandardOutput.ReadLineAsync(timeoutCts.Token)
            ?? throw new HutrException("Hutr exited before reporting API endpoint.");
        var match = StartupRegex().Match(line.Trim());
        if (!match.Success)
        {
            process.Kill(true);
            throw new HutrException("Unexpected Hutr startup output.");
        }

        var client = new HutrClient(match.Groups[1].Value, match.Groups[2].Value) { _process = process };
        return client;
    }

    public async Task<JsonElement> CallAsync(
        string method,
        Dictionary<string, object?>? parameters = null,
        CancellationToken cancellationToken = default)
    {
        if (_token is null)
        {
            throw new HutrException("HutrClient is disposed.");
        }

        var body = new Dictionary<string, object?> { ["method"] = method.Trim() };
        if (parameters is not null)
        {
            foreach (var kv in parameters)
            {
                body[kv.Key] = kv.Value;
            }
        }

        using var req = new HttpRequestMessage(HttpMethod.Post, $"{_origin}/api/v1")
        {
            Content = new StringContent(JsonSerializer.Serialize(body), Encoding.UTF8, "application/json")
        };
        req.Headers.Authorization = new AuthenticationHeaderValue("Bearer", _token);

        using var res = await _http.SendAsync(req, cancellationToken);
        var text = await res.Content.ReadAsStringAsync(cancellationToken);
        var code = (int)res.StatusCode;
        if (code is >= 300 and < 400)
        {
            throw new HutrException("Unexpected redirect from Hutr API.", code);
        }
        if (res.StatusCode is HttpStatusCode.Unauthorized or HttpStatusCode.Forbidden)
        {
            throw new HutrException("Unauthorized access to Hutr API.", code);
        }
        if (!res.IsSuccessStatusCode)
        {
            string message = $"Hutr API returned HTTP {code}";
            try
            {
                using var errDoc = JsonDocument.Parse(text);
                if (errDoc.RootElement.TryGetProperty("error", out var errProp) && errProp.GetString() is { } s)
                {
                    message = s;
                }
            }
            catch (JsonException)
            {
            }
            throw new HutrException(message, code);
        }

        using var doc = JsonDocument.Parse(text);
        return doc.RootElement.Clone();
    }

    public async Task<JsonElement> ListProfilesAsync(CancellationToken ct = default) =>
        (await CallAsync("list_profiles", null, ct)).GetProperty("profiles");

    public async Task<string> CreateProfileAsync(string name, string runtime = "local", string? presetId = null, CancellationToken ct = default)
    {
        var value = new Dictionary<string, object?>
        {
            ["name"] = name,
            ["presetId"] = presetId,
            ["settings"] = new Dictionary<string, object?> { ["runtime"] = runtime }
        };
        return (await CallAsync("save", new() { ["entity"] = "profile", ["value"] = value }, ct)).GetProperty("id").GetString()!;
    }

    public async Task<string> QuickCreateProfileAsync(QuickProfileSpec spec, CancellationToken ct = default) =>
        (await CallAsync("quick_create_profile", new() { ["spec"] = spec }, ct)).GetProperty("id").GetString()!;

    public async Task<string> DuplicateProfileAsync(string id, CancellationToken ct = default) =>
        (await CallAsync("duplicate_profile", new() { ["id"] = id }, ct)).GetProperty("id").GetString()!;

    public Task<JsonElement> DeleteProfileAsync(string id, bool wipeDisk = false, CancellationToken ct = default) =>
        CallAsync("delete_profile", new() { ["id"] = id, ["wipeDisk"] = wipeDisk }, ct);

    public Task<JsonElement> StartProfileAsync(string id, bool? headless = null, CancellationToken ct = default) =>
        headless.HasValue
            ? CallAsync("start", new() { ["id"] = id, ["headless"] = headless.Value }, ct)
            : CallAsync("start", new() { ["id"] = id }, ct);

    public Task<JsonElement> StopProfileAsync(string id, CancellationToken ct = default) =>
        CallAsync("stop", new() { ["id"] = id }, ct);

    public async Task<JsonElement> ListPresetsAsync(CancellationToken ct = default) =>
        (await CallAsync("list_presets", null, ct)).GetProperty("presets");

    public async Task<string> CreatePresetAsync(string name, Dictionary<string, object?>? changes = null, CancellationToken ct = default) =>
        (await CallAsync("create_preset", new() { ["name"] = name, ["changes"] = changes ?? new() }, ct)).GetProperty("id").GetString()!;

    public async Task<JsonElement> GetCookiesAsync(string id, CancellationToken ct = default) =>
        (await CallAsync("get_cookies", new() { ["id"] = id }, ct)).GetProperty("cookies");

    public async Task<int> ImportCookiesTextAsync(string id, string text, CancellationToken ct = default) =>
        (await CallAsync("import_cookies_text", new() { ["id"] = id, ["text"] = text }, ct)).GetProperty("imported").GetInt32();

    public async Task<string> ExportCookiesAsync(string id, string format = "json", CancellationToken ct = default) =>
        (await CallAsync("export_cookies", new() { ["id"] = id, ["format"] = format }, ct)).GetProperty("data").GetString()!;

    public Task<JsonElement> ClearCookiesAsync(string id, CancellationToken ct = default) =>
        CallAsync("clear_cookies", new() { ["id"] = id }, ct);

    public Task<JsonElement> CookieRobotAsync(string id, CookieRobotSpec spec, CancellationToken ct = default) =>
        CallAsync("cookie_robot", new() { ["id"] = id, ["spec"] = spec }, ct);

    public async Task<JsonElement> ListTabsAsync(string id, CancellationToken ct = default) =>
        (await CallAsync("list_tabs", new() { ["id"] = id }, ct)).GetProperty("tabs");

    public Task<JsonElement> OpenTabAsync(string id, string? url = null, bool background = false, CancellationToken ct = default) =>
        CallAsync("open_tab", new() { ["id"] = id, ["url"] = url, ["background"] = background }, ct);

    public Task<JsonElement> ActivateTabAsync(string id, string tab, CancellationToken ct = default) =>
        CallAsync("activate_tab", new() { ["id"] = id, ["tab"] = tab }, ct);

    public Task<JsonElement> CloseTabAsync(string id, string tab, CancellationToken ct = default) =>
        CallAsync("close_tab", new() { ["id"] = id, ["tab"] = tab }, ct);

    public Task<JsonElement> ExecuteAsync(string id, object step, string? tab = null, CancellationToken ct = default) =>
        CallAsync("execute", new() { ["id"] = id, ["tab"] = tab, ["step"] = step }, ct);

    public Task<JsonElement> MoveCursorAsync(string id, CursorMoveSpec spec, CancellationToken ct = default) =>
        CallAsync("move_cursor", new() { ["id"] = id, ["spec"] = spec }, ct);

    public Task<JsonElement> CdpCallAsync(string id, string cdpMethod, object? parameters = null, string? tab = null, CancellationToken ct = default) =>
        CallAsync("cdp_call", new()
        {
            ["id"] = id,
            ["tab"] = tab,
            ["cdpMethod"] = cdpMethod.Trim(),
            ["params"] = parameters ?? new { }
        }, ct);

    public async Task<string> SaveScenarioAsync(string name, object steps, CancellationToken ct = default) =>
        (await CallAsync("save", new()
        {
            ["entity"] = "scenario",
            ["value"] = new Dictionary<string, object?> { ["name"] = name, ["steps"] = steps }
        }, ct)).GetProperty("id").GetString()!;

    public async Task<string> RunScenarioAsync(string id, string scenarioId, string? tab = null, Dictionary<string, string>? inputs = null, CancellationToken ct = default) =>
        (await CallAsync("run", new()
        {
            ["id"] = id,
            ["scenario"] = scenarioId,
            ["tab"] = tab,
            ["inputs"] = inputs ?? new()
        }, ct)).GetProperty("id").GetString()!;

    public Task<JsonElement> GetRunAsync(string id, int waitMs = 0, CancellationToken ct = default) =>
        CallAsync("get_run", new() { ["id"] = id, ["waitMs"] = waitMs }, ct);

    public Task<JsonElement> CheckProxyAsync(string id, CancellationToken ct = default) =>
        CallAsync("check_proxy", new() { ["id"] = id }, ct);

    public Task<JsonElement> ProbeProxyIpAsync(string id, CancellationToken ct = default) =>
        CallAsync("probe_proxy_ip", new() { ["id"] = id }, ct);

    public Task<JsonElement> JournalAsync(object? filter = null, CancellationToken ct = default) =>
        CallAsync("journal", new() { ["filter"] = filter ?? new { } }, ct);

    public void Dispose()
    {
        _token = null;
        if (_process is not null)
        {
            try
            {
                _process.StandardInput.Close();
                _process.WaitForExit(15000);
            }
            catch (Exception)
            {
            }
            _process.Dispose();
            _process = null;
        }
        _http.Dispose();
    }
}
