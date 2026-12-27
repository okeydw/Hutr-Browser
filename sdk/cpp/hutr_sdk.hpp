#ifndef HUTR_SDK_HPP
#define HUTR_SDK_HPP

#include "../c/hutr_sdk.h"

#include <stdexcept>
#include <string>
#include <utility>

namespace hutr {

class Error : public std::runtime_error {
public:
    Error(const std::string &message, int status = 0)
        : std::runtime_error(message), status_(status) {}

    int status() const noexcept { return status_; }

private:
    int status_;
};

class Client {
public:
    Client(const std::string &origin, const std::string &token, bool allow_remote = false)
        : handle_(hutr_client_create(origin.c_str(), token.c_str(), allow_remote ? 1 : 0)) {
        if (!handle_) {
            throw Error("Invalid Hutr origin or token");
        }
    }

    static Client from_env() {
        hutr_client_t *raw = hutr_client_from_env();
        if (!raw) {
            throw Error("Set valid HUTR_ORIGIN and HUTR_TOKEN environment variables");
        }
        return Client(raw);
    }

    ~Client() {
        if (handle_) {
            hutr_client_destroy(handle_);
        }
    }

    Client(const Client &) = delete;
    Client &operator=(const Client &) = delete;

    Client(Client &&other) noexcept : handle_(std::exchange(other.handle_, nullptr)) {}
    Client &operator=(Client &&other) noexcept {
        if (this != &other) {
            if (handle_) {
                hutr_client_destroy(handle_);
            }
            handle_ = std::exchange(other.handle_, nullptr);
        }
        return *this;
    }

    std::string call_raw(const std::string &json_payload) {
        hutr_response_t resp{};
        return unwrap(hutr_call_raw(handle_, json_payload.c_str(), &resp), resp);
    }

    std::string list_profiles() {
        hutr_response_t resp{};
        return unwrap(hutr_list_profiles(handle_, &resp), resp);
    }

    std::string create_profile(const std::string &name, const std::string &runtime = "local") {
        hutr_response_t resp{};
        return unwrap(hutr_create_profile(handle_, name.c_str(), runtime.c_str(), &resp), resp);
    }

    std::string quick_create_profile(
        const std::string &name = "",
        const std::string &browser = "",
        const std::string &os_name = "",
        bool disposable = false
    ) {
        hutr_response_t resp{};
        return unwrap(
            hutr_quick_create_profile(
                handle_,
                name.empty() ? nullptr : name.c_str(),
                browser.empty() ? nullptr : browser.c_str(),
                os_name.empty() ? nullptr : os_name.c_str(),
                disposable ? 1 : 0,
                &resp
            ),
            resp
        );
    }

    std::string duplicate_profile(const std::string &id) {
        hutr_response_t resp{};
        return unwrap(hutr_duplicate_profile(handle_, id.c_str(), &resp), resp);
    }

    std::string delete_profile(const std::string &id, bool wipe_disk = false) {
        hutr_response_t resp{};
        return unwrap(hutr_delete_profile(handle_, id.c_str(), wipe_disk ? 1 : 0, &resp), resp);
    }

    std::string start_profile(const std::string &id, bool headless = true) {
        hutr_response_t resp{};
        return unwrap(hutr_start_profile(handle_, id.c_str(), headless ? 1 : 0, &resp), resp);
    }

    std::string stop_profile(const std::string &id) {
        hutr_response_t resp{};
        return unwrap(hutr_stop_profile(handle_, id.c_str(), &resp), resp);
    }

    std::string list_presets() {
        hutr_response_t resp{};
        return unwrap(hutr_list_presets(handle_, &resp), resp);
    }

    std::string get_cookies(const std::string &id) {
        hutr_response_t resp{};
        return unwrap(hutr_get_cookies(handle_, id.c_str(), &resp), resp);
    }

    std::string import_cookies_text(const std::string &id, const std::string &text) {
        hutr_response_t resp{};
        return unwrap(hutr_import_cookies_text(handle_, id.c_str(), text.c_str(), &resp), resp);
    }

    std::string export_cookies(const std::string &id, const std::string &format = "json") {
        hutr_response_t resp{};
        return unwrap(hutr_export_cookies(handle_, id.c_str(), format.c_str(), &resp), resp);
    }

    std::string clear_cookies(const std::string &id) {
        hutr_response_t resp{};
        return unwrap(hutr_clear_cookies(handle_, id.c_str(), &resp), resp);
    }

    std::string list_tabs(const std::string &id) {
        hutr_response_t resp{};
        return unwrap(hutr_list_tabs(handle_, id.c_str(), &resp), resp);
    }

    std::string open_tab(const std::string &id, const std::string &url = "", bool background = false) {
        hutr_response_t resp{};
        return unwrap(
            hutr_open_tab(
                handle_,
                id.c_str(),
                url.empty() ? nullptr : url.c_str(),
                background ? 1 : 0,
                &resp
            ),
            resp
        );
    }

    std::string activate_tab(const std::string &id, const std::string &tab) {
        hutr_response_t resp{};
        return unwrap(hutr_activate_tab(handle_, id.c_str(), tab.c_str(), &resp), resp);
    }

    std::string close_tab(const std::string &id, const std::string &tab) {
        hutr_response_t resp{};
        return unwrap(hutr_close_tab(handle_, id.c_str(), tab.c_str(), &resp), resp);
    }

    std::string cdp_call(
        const std::string &id,
        const std::string &cdp_method,
        const std::string &params_json = "{}",
        const std::string &tab = ""
    ) {
        hutr_response_t resp{};
        return unwrap(
            hutr_cdp_call(
                handle_,
                id.c_str(),
                tab.empty() ? nullptr : tab.c_str(),
                cdp_method.c_str(),
                params_json.c_str(),
                &resp
            ),
            resp
        );
    }

    std::string check_proxy(const std::string &id) {
        hutr_response_t resp{};
        return unwrap(hutr_check_proxy(handle_, id.c_str(), &resp), resp);
    }

    std::string probe_proxy_ip(const std::string &id) {
        hutr_response_t resp{};
        return unwrap(hutr_probe_proxy_ip(handle_, id.c_str(), &resp), resp);
    }

    std::string journal(const std::string &filter_json = "{}") {
        hutr_response_t resp{};
        return unwrap(hutr_journal(handle_, filter_json.c_str(), &resp), resp);
    }

private:
    explicit Client(hutr_client_t *handle) : handle_(handle) {}

    static std::string unwrap(int rc, hutr_response_t &resp) {
        std::string body = resp.body ? std::string(resp.body, resp.body_len) : std::string();
        int status = resp.status;
        hutr_response_free(&resp);
        if (rc != 0) {
            throw Error(body.empty() ? "Hutr request failed" : body, status);
        }
        return body;
    }

    hutr_client_t *handle_;
};

}

#endif
