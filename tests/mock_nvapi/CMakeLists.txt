# Stand-in nvapi64.dll for tests/e2e.ps1. Compiled against NVIDIA's own headers, so it also checks the declarations
# in src/win/nvapi_store.rs. MSVC only.
cmake_minimum_required(VERSION 3.22)
project(vegazero_mock_nvapi LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
add_library(mock_nvapi SHARED mock_nvapi.cpp)
set_target_properties(mock_nvapi PROPERTIES OUTPUT_NAME nvapi64)
target_compile_options(mock_nvapi PRIVATE /W4 /permissive- /utf-8 /EHsc)
target_compile_definitions(mock_nvapi PRIVATE UNICODE _UNICODE WIN32_LEAN_AND_MEAN NOMINMAX _WIN32_WINNT=0x0A00)
target_include_directories(mock_nvapi SYSTEM PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../../external/nvapi)
