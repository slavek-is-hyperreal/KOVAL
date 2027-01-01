# SPDX-License-Identifier: 0BSD
# For the real Meson, and for tests/stand-in-meson, which reads only the lines with `executable`.
project('meson-nasm', 'c', version : '1', meson_version : '>= 1.0')
add_languages('nasm', native : false)
add_project_arguments('-DOPT_answer=' + get_option('answer'), language : 'c')
executable('prog', 'main.c', 'seven.asm', install : true)
