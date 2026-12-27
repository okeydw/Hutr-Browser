cmake_minimum_required(VERSION 3.16)
project(hutr_sdk_c C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)

add_library(hutr_sdk STATIC hutr_sdk.c)
target_include_directories(hutr_sdk PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})
if(WIN32)
    target_link_libraries(hutr_sdk PUBLIC ws2_32)
endif()

add_executable(hutr_c_example example.c)
target_link_libraries(hutr_c_example PRIVATE hutr_sdk)
