#include "hutr_sdk.h"

#include <stdio.h>

int main(void) {
    hutr_client_t *client = hutr_client_from_env();
    if (!client) {
        fprintf(stderr, "Set HUTR_ORIGIN and HUTR_TOKEN\n");
        return 1;
    }
    hutr_response_t resp;
    int rc = hutr_list_profiles(client, &resp);
    if (rc != 0) {
        fprintf(stderr, "Request failed (rc=%d status=%d): %s\n", rc, resp.status, resp.body ? resp.body : "");
        hutr_response_free(&resp);
        hutr_client_destroy(client);
        return 1;
    }
    printf("%s\n", resp.body ? resp.body : "{}");
    hutr_response_free(&resp);
    hutr_client_destroy(client);
    return 0;
}
