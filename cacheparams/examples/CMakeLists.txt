cmake_minimum_required(VERSION 3.16)
project(cacheparams_example C CXX)
set(CMAKE_CXX_STANDARD 17)
# Plain cmake, no values needed. With values: cmake -DCMAKE_C_FLAGS=-DCACHEPARAMS_L1D_BYTES=49152 (fresh build dir).
add_executable(hello_c hello.c)
add_executable(hello_cpp hello.cpp)
target_include_directories(hello_c PRIVATE ../c)
target_include_directories(hello_cpp PRIVATE ../c)
