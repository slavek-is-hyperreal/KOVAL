# SPDX-License-Identifier: 0BSD
# Regenerate "configure" with: autoconf
AC_INIT([i686check], [1.0])
AC_CONFIG_SRCDIR([main.c])
AC_PROG_CC
AC_PROG_CXX
AC_SYS_LARGEFILE
AC_CHECK_SIZEOF([void *])
AS_IF([test "$ac_cv_sizeof_void_p" != 4], [AC_MSG_ERROR([not a 32-bit build])])
AS_IF([test "$cross_compiling" = yes], [AC_MSG_ERROR([test programs do not run])])
AC_CHECK_LIB([m], [sqrt])
AC_CONFIG_FILES([Makefile])
AC_OUTPUT
