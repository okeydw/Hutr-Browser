#ifndef HUTR_SDK_H
#define HUTR_SDK_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct hutr_client hutr_client_t;

typedef struct hutr_response {
    int status;
    int error_code;
    char *body;
    size_t body_len;
} hutr_response_t;

hutr_client_t *hutr_client_create(const char *origin, const char *token, int allow_remote);
hutr_client_t *hutr_client_from_env(void);
void hutr_client_destroy(hutr_client_t *client);
void hutr_response_free(hutr_response_t *resp);

int hutr_call_raw(hutr_client_t *client, const char *json_payload, hutr_response_t *out);
int hutr_list_profiles(hutr_client_t *client, hutr_response_t *out);
int hutr_create_profile(hutr_client_t *client, const char *name, const char *runtime, hutr_response_t *out);
int hutr_quick_create_profile(hutr_client_t *client, const char *name, const char *browser, const char *os_name, int disposable, hutr_response_t *out);
int hutr_duplicate_profile(hutr_client_t *client, const char *id, hutr_response_t *out);
int hutr_delete_profile(hutr_client_t *client, const char *id, int wipe_disk, hutr_response_t *out);
int hutr_start_profile(hutr_client_t *client, const char *id, int headless, hutr_response_t *out);
int hutr_stop_profile(hutr_client_t *client, const char *id, hutr_response_t *out);
int hutr_list_presets(hutr_client_t *client, hutr_response_t *out);
int hutr_get_cookies(hutr_client_t *client, const char *id, hutr_response_t *out);
int hutr_import_cookies_text(hutr_client_t *client, const char *id, const char *text, hutr_response_t *out);
int hutr_export_cookies(hutr_client_t *client, const char *id, const char *format, hutr_response_t *out);
int hutr_clear_cookies(hutr_client_t *client, const char *id, hutr_response_t *out);
int hutr_list_tabs(hutr_client_t *client, const char *id, hutr_response_t *out);
int hutr_open_tab(hutr_client_t *client, const char *id, const char *url, int background, hutr_response_t *out);
int hutr_activate_tab(hutr_client_t *client, const char *id, const char *tab, hutr_response_t *out);
int hutr_close_tab(hutr_client_t *client, const char *id, const char *tab, hutr_response_t *out);
int hutr_cdp_call(hutr_client_t *client, const char *id, const char *tab, const char *cdp_method, const char *params_json, hutr_response_t *out);
int hutr_check_proxy(hutr_client_t *client, const char *id, hutr_response_t *out);
int hutr_probe_proxy_ip(hutr_client_t *client, const char *id, hutr_response_t *out);
int hutr_journal(hutr_client_t *client, const char *filter_json, hutr_response_t *out);

#ifdef __cplusplus
}
#endif

#endif
