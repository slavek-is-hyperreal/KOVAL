# KOVAL i686 toolchain (CMAKE_TOOLCHAIN_FILE of a 32-bit build). CMAKE_SYSTEM_NAME is left unset on
# purpose: this is not cross-compiling, the build VM runs 32-bit programs, so try_run works and
# tools built during the build run. The compilers are the wrappers first on PATH. Libraries, headers
# and packages are looked for in the Debian 12 i386 sysroot and in the project only.
set(CMAKE_LIBRARY_ARCHITECTURE i386-linux-gnu)
set(CMAKE_FIND_ROOT_PATH /usr/lib/koval/i686/sysroot /run/in/src /run/in/build /run/in/stage)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
