#include "hutr_sdk.h"

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
typedef SOCKET hutr_sock_t;
#define HUTR_INVALID_SOCK INVALID_SOCKET
#define hutr_close_sock closesocket
#else
#include <arpa/inet.h>
#include <netdb.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <unistd.h>
typedef int hutr_sock_t;
#define HUTR_INVALID_SOCK (-1)
#define hutr_close_sock close
#endif

struct hutr_client {
    char *host;
    char *port;
    char *host_header;
    char *token;
};

typedef struct hutr_buf {
    char *data;
    size_t len;
    size_t cap;
} hutr_buf_t;

static int buf_reserve(hutr_buf_t *b, size_t extra) {
    if (b->len + extra + 1 <= b->cap) {
        return 0;
    }
    size_t next = b->cap ? b->cap * 2 : 256;
    while (next < b->len + extra + 1) {
        next *= 2;
    }
    char *p = (char *)realloc(b->data, next);
    if (!p) {
        return -1;
    }
    b->data = p;
    b->cap = next;
    return 0;
}

static int buf_append_mem(hutr_buf_t *b, const char *s, size_t n) {
    if (buf_reserve(b, n) != 0) {
        return -1;
    }
    memcpy(b->data + b->len, s, n);
    b->len += n;
    b->data[b->len] = '\0';
    return 0;
}

static int buf_append_str(hutr_buf_t *b, const char *s) {
    return buf_append_mem(b, s, strlen(s));
}

static int buf_append_json_str(hutr_buf_t *b, const char *s) {
    if (buf_append_mem(b, "\"", 1) != 0) {
        return -1;
    }
    for (const unsigned char *p = (const unsigned char *)s; *p; ++p) {
        unsigned char c = *p;
        if (c == '"' || c == '\\') {
            char esc[2] = {'\\', (char)c};
            if (buf_append_mem(b, esc, 2) != 0) {
                return -1;
            }
        } else if (c == '\n') {
            if (buf_append_mem(b, "\\n", 2) != 0) {
                return -1;
            }
        } else if (c == '\r') {
            if (buf_append_mem(b, "\\r", 2) != 0) {
                return -1;
            }
        } else if (c == '\t') {
            if (buf_append_mem(b, "\\t", 2) != 0) {
                return -1;
            }
        } else if (c < 0x20) {
            char esc[7];
            snprintf(esc, sizeof(esc), "\\u%04x", c);
            if (buf_append_mem(b, esc, 6) != 0) {
                return -1;
            }
        } else {
            if (buf_append_mem(b, (const char *)&c, 1) != 0) {
                return -1;
            }
        }
    }
    return buf_append_mem(b, "\"", 1);
}

static char *hutr_strdup_len(const char *s, size_t n) {
    char *out = (char *)malloc(n + 1);
    if (!out) {
        return NULL;
    }
    memcpy(out, s, n);
    out[n] = '\0';
    return out;
}

static int is_valid_token(const char *token) {
    if (!token || strlen(token) != 64) {
        return 0;
    }
    for (size_t i = 0; i < 64; ++i) {
        unsigned char c = (unsigned char)token[i];
        if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'))) {
            return 0;
        }
    }
    return 1;
}

static int is_valid_port(const char *port) {
    if (!port || !*port || strlen(port) > 5) {
        return 0;
    }
    long v = 0;
    for (const char *p = port; *p; ++p) {
        if (!isdigit((unsigned char)*p)) {
            return 0;
        }
        v = v * 10 + (*p - '0');
    }
    return v >= 1 && v <= 65535;
}

#ifdef _WIN32
static int hutr_wsa_init(void) {
    static int initialized = 0;
    if (!initialized) {
        WSADATA wsa;
        if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0) {
            return -1;
        }
        initialized = 1;
    }
    return 0;
}
#endif

hutr_client_t *hutr_client_create(const char *origin, const char *token, int allow_remote) {
    if (!origin || !is_valid_token(token)) {
        return NULL;
    }
    if (strncmp(origin, "http://", 7) != 0) {
        return NULL;
    }
    const char *authority = origin + 7;
    size_t auth_len = strlen(authority);
    while (auth_len > 0 && authority[auth_len - 1] == '/') {
        --auth_len;
    }
    if (auth_len == 0) {
        return NULL;
    }
    for (size_t i = 0; i < auth_len; ++i) {
        char c = authority[i];
        if (c == '/' || c == '?' || c == '#' || c == '@') {
            return NULL;
        }
    }
    const char *colon = NULL;
    for (size_t i = 0; i < auth_len; ++i) {
        if (authority[i] == ':') {
            colon = authority + i;
        }
    }
    char *host = NULL;
    char *port = NULL;
    if (colon) {
        host = hutr_strdup_len(authority, (size_t)(colon - authority));
        port = hutr_strdup_len(colon + 1, auth_len - (size_t)(colon - authority) - 1);
    } else {
        host = hutr_strdup_len(authority, auth_len);
        port = hutr_strdup_len("80", 2);
    }
    if (!host || !port || !*host || !is_valid_port(port)) {
        free(host);
        free(port);
        return NULL;
    }
    if (!allow_remote && strcmp(host, "127.0.0.1") != 0) {
        free(host);
        free(port);
        return NULL;
    }
    char *host_header = hutr_strdup_len(authority, auth_len);
    char *tok_copy = hutr_strdup_len(token, 64);
    hutr_client_t *client = (hutr_client_t *)calloc(1, sizeof(hutr_client_t));
    if (!client || !host_header || !tok_copy) {
        free(host);
        free(port);
        free(host_header);
        free(tok_copy);
        free(client);
        return NULL;
    }
    client->host = host;
    client->port = port;
    client->host_header = host_header;
    client->token = tok_copy;
#ifdef _WIN32
    if (hutr_wsa_init() != 0) {
        hutr_client_destroy(client);
        return NULL;
    }
#endif
    return client;
}

hutr_client_t *hutr_client_from_env(void) {
    const char *origin = getenv("HUTR_ORIGIN");
    const char *token = getenv("HUTR_TOKEN");
    const char *remote = getenv("HUTR_ALLOW_REMOTE");
    int allow = (remote && strcmp(remote, "1") == 0) ? 1 : 0;
    return hutr_client_create(origin, token, allow);
}

void hutr_client_destroy(hutr_client_t *client) {
    if (!client) {
        return;
    }
    free(client->host);
    free(client->port);
    free(client->host_header);
    free(client->token);
    free(client);
}

void hutr_response_free(hutr_response_t *resp) {
    if (!resp) {
        return;
    }
    free(resp->body);
    resp->body = NULL;
    resp->body_len = 0;
    resp->status = 0;
    resp->error_code = 0;
}

static int ci_contains(const char *haystack, const char *needle) {
    size_t nlen = strlen(needle);
    for (const char *p = haystack; *p; ++p) {
        size_t i = 0;
        while (i < nlen && p[i] && tolower((unsigned char)p[i]) == tolower((unsigned char)needle[i])) {
            ++i;
        }
        if (i == nlen) {
            return 1;
        }
    }
    return 0;
}

static int decode_chunked(const char *src, size_t src_len, hutr_buf_t *out) {
    size_t pos = 0;
    while (pos < src_len) {
        const char *line_end = strstr(src + pos, "\r\n");
        if (!line_end) {
            return -1;
        }
        size_t chunk_size = 0;
        if (sscanf(src + pos, "%zx", &chunk_size) != 1) {
            return -1;
        }
        pos = (size_t)(line_end - src) + 2;
        if (chunk_size == 0) {
            break;
        }
        if (pos + chunk_size > src_len) {
            return -1;
        }
        if (buf_append_mem(out, src + pos, chunk_size) != 0) {
            return -1;
        }
        pos += chunk_size;
        if (pos + 2 <= src_len && src[pos] == '\r' && src[pos + 1] == '\n') {
            pos += 2;
        }
    }
    return 0;
}

static int send_all(hutr_sock_t sock, const char *data, size_t len) {
    size_t sent = 0;
    while (sent < len) {
#ifdef _WIN32
        int n = send(sock, data + sent, (int)(len - sent), 0);
#else
        ssize_t n = send(sock, data + sent, len - sent, 0);
#endif
        if (n <= 0) {
            return -1;
        }
        sent += (size_t)n;
    }
    return 0;
}

int hutr_call_raw(hutr_client_t *client, const char *json_payload, hutr_response_t *out) {
    if (!client || !json_payload || !out) {
        return -1;
    }
    memset(out, 0, sizeof(*out));

    struct addrinfo hints;
    struct addrinfo *res = NULL;
    memset(&hints, 0, sizeof(hints));
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    if (getaddrinfo(client->host, client->port, &hints, &res) != 0) {
        out->error_code = -2;
        return -2;
    }

    hutr_sock_t sock = HUTR_INVALID_SOCK;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        sock = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (sock == HUTR_INVALID_SOCK) {
            continue;
        }
        if (connect(sock, ai->ai_addr, (int)ai->ai_addrlen) == 0) {
            break;
        }
        hutr_close_sock(sock);
        sock = HUTR_INVALID_SOCK;
    }
    freeaddrinfo(res);
    if (sock == HUTR_INVALID_SOCK) {
        out->error_code = -3;
        return -3;
    }

    size_t payload_len = strlen(json_payload);
    hutr_buf_t req = {0};
    char header[512];
    int hlen = snprintf(
        header,
        sizeof(header),
        "POST /api/v1 HTTP/1.1\r\n"
        "Host: %s\r\n"
        "Authorization: Bearer %s\r\n"
        "Content-Type: application/json\r\n"
        "Content-Length: %zu\r\n"
        "Connection: close\r\n\r\n",
        client->host_header,
        client->token,
        payload_len
    );
    if (hlen < 0 || (size_t)hlen >= sizeof(header) ||
        buf_append_mem(&req, header, (size_t)hlen) != 0 ||
        buf_append_mem(&req, json_payload, payload_len) != 0 ||
        send_all(sock, req.data, req.len) != 0) {
        free(req.data);
        hutr_close_sock(sock);
        out->error_code = -4;
        return -4;
    }
    free(req.data);

    hutr_buf_t raw = {0};
    char chunk[4096];
    for (;;) {
#ifdef _WIN32
        int n = recv(sock, chunk, sizeof(chunk), 0);
#else
        ssize_t n = recv(sock, chunk, sizeof(chunk), 0);
#endif
        if (n < 0) {
            free(raw.data);
            hutr_close_sock(sock);
            out->error_code = -5;
            return -5;
        }
        if (n == 0) {
            break;
        }
        if (buf_append_mem(&raw, chunk, (size_t)n) != 0) {
            free(raw.data);
            hutr_close_sock(sock);
            out->error_code = -6;
            return -6;
        }
    }
    hutr_close_sock(sock);

    if (!raw.data) {
        out->error_code = -7;
        return -7;
    }
    char *sep = strstr(raw.data, "\r\n\r\n");
    if (!sep) {
        free(raw.data);
        out->error_code = -8;
        return -8;
    }
    *sep = '\0';
    int status = 0;
    sscanf(raw.data, "HTTP/%*d.%*d %d", &status);
    const char *body_start = sep + 4;
    size_t body_len = raw.len - (size_t)(body_start - raw.data);
    hutr_buf_t body = {0};
    if (ci_contains(raw.data, "transfer-encoding: chunked")) {
        if (decode_chunked(body_start, body_len, &body) != 0) {
            free(body.data);
            free(raw.data);
            out->error_code = -9;
            return -9;
        }
    } else if (buf_append_mem(&body, body_start, body_len) != 0) {
        free(raw.data);
        out->error_code = -6;
        return -6;
    }
    free(raw.data);
    out->status = status;
    out->body = body.data;
    out->body_len = body.len;
    out->error_code = 0;
    return (status >= 200 && status < 300) ? 0 : status;
}

static int call_buf(hutr_client_t *client, hutr_buf_t *payload, hutr_response_t *out) {
    if (!payload->data) {
        return -1;
    }
    int rc = hutr_call_raw(client, payload->data, out);
    free(payload->data);
    payload->data = NULL;
    return rc;
}

int hutr_list_profiles(hutr_client_t *client, hutr_response_t *out) {
    return hutr_call_raw(client, "{\"method\":\"list_profiles\"}", out);
}

int hutr_create_profile(hutr_client_t *client, const char *name, const char *runtime, hutr_response_t *out) {
    if (!name) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"save\",\"entity\":\"profile\",\"value\":{\"name\":") != 0 ||
        buf_append_json_str(&b, name) != 0 ||
        buf_append_str(&b, ",\"settings\":{\"runtime\":") != 0 ||
        buf_append_json_str(&b, runtime ? runtime : "local") != 0 ||
        buf_append_str(&b, "}}}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

int hutr_quick_create_profile(hutr_client_t *client, const char *name, const char *browser, const char *os_name, int disposable, hutr_response_t *out) {
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"quick_create_profile\",\"spec\":{\"disposable\":") != 0 ||
        buf_append_str(&b, disposable ? "true" : "false") != 0) {
        free(b.data);
        return -1;
    }
    if (name && *name) {
        if (buf_append_str(&b, ",\"name\":") != 0 || buf_append_json_str(&b, name) != 0) {
            free(b.data);
            return -1;
        }
    }
    if (browser && *browser) {
        if (buf_append_str(&b, ",\"browser\":") != 0 || buf_append_json_str(&b, browser) != 0) {
            free(b.data);
            return -1;
        }
    }
    if (os_name && *os_name) {
        if (buf_append_str(&b, ",\"os\":") != 0 || buf_append_json_str(&b, os_name) != 0) {
            free(b.data);
            return -1;
        }
    }
    if (buf_append_str(&b, "}}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

static int simple_id_call(hutr_client_t *client, const char *method, const char *id, hutr_response_t *out) {
    if (!id) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":") != 0 ||
        buf_append_json_str(&b, method) != 0 ||
        buf_append_str(&b, ",\"id\":") != 0 ||
        buf_append_json_str(&b, id) != 0 ||
        buf_append_str(&b, "}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

int hutr_duplicate_profile(hutr_client_t *client, const char *id, hutr_response_t *out) {
    return simple_id_call(client, "duplicate_profile", id, out);
}

int hutr_delete_profile(hutr_client_t *client, const char *id, int wipe_disk, hutr_response_t *out) {
    if (!id) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"delete_profile\",\"id\":") != 0 ||
        buf_append_json_str(&b, id) != 0 ||
        buf_append_str(&b, ",\"wipeDisk\":") != 0 ||
        buf_append_str(&b, wipe_disk ? "true}" : "false}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

int hutr_start_profile(hutr_client_t *client, const char *id, int headless, hutr_response_t *out) {
    if (!id) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"start\",\"id\":") != 0 ||
        buf_append_json_str(&b, id) != 0 ||
        buf_append_str(&b, ",\"headless\":") != 0 ||
        buf_append_str(&b, headless ? "true}" : "false}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

int hutr_stop_profile(hutr_client_t *client, const char *id, hutr_response_t *out) {
    return simple_id_call(client, "stop", id, out);
}

int hutr_list_presets(hutr_client_t *client, hutr_response_t *out) {
    return hutr_call_raw(client, "{\"method\":\"list_presets\"}", out);
}

int hutr_get_cookies(hutr_client_t *client, const char *id, hutr_response_t *out) {
    return simple_id_call(client, "get_cookies", id, out);
}

int hutr_import_cookies_text(hutr_client_t *client, const char *id, const char *text, hutr_response_t *out) {
    if (!id || !text) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"import_cookies_text\",\"id\":") != 0 ||
        buf_append_json_str(&b, id) != 0 ||
        buf_append_str(&b, ",\"text\":") != 0 ||
        buf_append_json_str(&b, text) != 0 ||
        buf_append_str(&b, "}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

int hutr_export_cookies(hutr_client_t *client, const char *id, const char *format, hutr_response_t *out) {
    if (!id) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"export_cookies\",\"id\":") != 0 ||
        buf_append_json_str(&b, id) != 0 ||
        buf_append_str(&b, ",\"format\":") != 0 ||
        buf_append_json_str(&b, format ? format : "json") != 0 ||
        buf_append_str(&b, "}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

int hutr_clear_cookies(hutr_client_t *client, const char *id, hutr_response_t *out) {
    return simple_id_call(client, "clear_cookies", id, out);
}

int hutr_list_tabs(hutr_client_t *client, const char *id, hutr_response_t *out) {
    return simple_id_call(client, "list_tabs", id, out);
}

int hutr_open_tab(hutr_client_t *client, const char *id, const char *url, int background, hutr_response_t *out) {
    if (!id) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"open_tab\",\"id\":") != 0 ||
        buf_append_json_str(&b, id) != 0 ||
        buf_append_str(&b, ",\"background\":") != 0 ||
        buf_append_str(&b, background ? "true" : "false") != 0) {
        free(b.data);
        return -1;
    }
    if (url && *url) {
        if (buf_append_str(&b, ",\"url\":") != 0 || buf_append_json_str(&b, url) != 0) {
            free(b.data);
            return -1;
        }
    }
    if (buf_append_str(&b, "}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

static int tab_id_call(hutr_client_t *client, const char *method, const char *id, const char *tab, hutr_response_t *out) {
    if (!id || !tab) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":") != 0 ||
        buf_append_json_str(&b, method) != 0 ||
        buf_append_str(&b, ",\"id\":") != 0 ||
        buf_append_json_str(&b, id) != 0 ||
        buf_append_str(&b, ",\"tab\":") != 0 ||
        buf_append_json_str(&b, tab) != 0 ||
        buf_append_str(&b, "}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

int hutr_activate_tab(hutr_client_t *client, const char *id, const char *tab, hutr_response_t *out) {
    return tab_id_call(client, "activate_tab", id, tab, out);
}

int hutr_close_tab(hutr_client_t *client, const char *id, const char *tab, hutr_response_t *out) {
    return tab_id_call(client, "close_tab", id, tab, out);
}

int hutr_cdp_call(hutr_client_t *client, const char *id, const char *tab, const char *cdp_method, const char *params_json, hutr_response_t *out) {
    if (!id || !cdp_method || !strchr(cdp_method, '.')) {
        return -1;
    }
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"cdp_call\",\"id\":") != 0 ||
        buf_append_json_str(&b, id) != 0 ||
        buf_append_str(&b, ",\"cdpMethod\":") != 0 ||
        buf_append_json_str(&b, cdp_method) != 0 ||
        buf_append_str(&b, ",\"params\":") != 0 ||
        buf_append_str(&b, (params_json && *params_json) ? params_json : "{}") != 0) {
        free(b.data);
        return -1;
    }
    if (tab && *tab) {
        if (buf_append_str(&b, ",\"tab\":") != 0 || buf_append_json_str(&b, tab) != 0) {
            free(b.data);
            return -1;
        }
    }
    if (buf_append_str(&b, "}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}

int hutr_check_proxy(hutr_client_t *client, const char *id, hutr_response_t *out) {
    return simple_id_call(client, "check_proxy", id, out);
}

int hutr_probe_proxy_ip(hutr_client_t *client, const char *id, hutr_response_t *out) {
    return simple_id_call(client, "probe_proxy_ip", id, out);
}

int hutr_journal(hutr_client_t *client, const char *filter_json, hutr_response_t *out) {
    hutr_buf_t b = {0};
    if (buf_append_str(&b, "{\"method\":\"journal\",\"filter\":") != 0 ||
        buf_append_str(&b, (filter_json && *filter_json) ? filter_json : "{}") != 0 ||
        buf_append_str(&b, "}") != 0) {
        free(b.data);
        return -1;
    }
    return call_buf(client, &b, out);
}
