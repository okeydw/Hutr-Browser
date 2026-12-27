cmake_minimum_required(VERSION 3.16)
project(hutr_sdk_cpp LANGUAGES C CXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_library(hutr_sdk_c STATIC ../c/hutr_sdk.c)
target_include_directories(hutr_sdk_c PUBLIC ../c)
if(WIN32)
    target_link_libraries(hutr_sdk_c PUBLIC ws2_32)
endif()

add_executable(hutr_cpp_example example.cpp)
target_include_directories(hutr_cpp_example PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
target_link_libraries(hutr_cpp_example PRIVATE hutr_sdk_c)
