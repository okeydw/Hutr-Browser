#include "hutr_sdk.hpp"

#include <iostream>

int main() {
    try {
        auto client = hutr::Client::from_env();
        std::cout << client.list_profiles() << "\n";
        return 0;
    } catch (const hutr::Error &err) {
        std::cerr << "Error (" << err.status() << "): " << err.what() << "\n";
        return 1;
    }
}
