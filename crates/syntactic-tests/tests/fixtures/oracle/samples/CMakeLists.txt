cmake_minimum_required(VERSION 3.20)
project(orbit VERSION 0.3.1 LANGUAGES C CXX)

# Options
option(ORBIT_TESTS "Build the tests" ON)
set(CMAKE_CXX_STANDARD 20)

add_library(orbit STATIC src/orbit.cpp src/point.cpp)
target_include_directories(orbit PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}/include)

if(ORBIT_TESTS AND NOT WIN32)
  enable_testing()
  add_executable(orbit_tests tests/main.cpp)
  target_link_libraries(orbit_tests PRIVATE orbit)
  add_test(NAME orbit_tests COMMAND orbit_tests)
endif()

message(STATUS "orbit ${PROJECT_VERSION}")
