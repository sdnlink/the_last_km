#define _GNU_SOURCE
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

/* This small entry point is linked against the host baseline, not GTK/WebKit.
 * The GUI and its helpers use the application's private loader and libraries.
 * System libc and the environment of the parent process are never changed. */
#ifndef HELPER_DEPTH
#define HELPER_DEPTH 0
#endif

static void path(char *output, size_t size, const char *root, const char *suffix) {
    if (snprintf(output, size, "%s/%s", root, suffix) >= (int)size) {
        fputs("Auto Monitor: application path is too long\n", stderr);
        exit(1);
    }
}

#if !HELPER_DEPTH
static void remember(const char *name) {
    char backup[128];
    const char *previous = getenv(name);
    if (snprintf(backup, sizeof(backup), "AUTO_MONITOR_ORIGINAL_%s", name) >= (int)sizeof(backup)) exit(1);
    if (previous) setenv(backup, previous, 1);
    else unsetenv(backup);
}

static void setting(const char *name, const char *root, const char *suffix) {
    char value[PATH_MAX];
    path(value, sizeof(value), root, suffix);
    remember(name);
    if (setenv(name, value, 1)) {
        perror(name);
        exit(1);
    }
}
#endif

int main(int argc, char **argv) {
    char self[PATH_MAX], root[PATH_MAX], loader[PATH_MAX], program[PATH_MAX];
    char libraries[3 * PATH_MAX], private_lib[PATH_MAX], libc_lib[PATH_MAX];
    ssize_t length = readlink("/proc/self/exe", self, sizeof(self) - 1);
    if (length < 0 || length >= (ssize_t)sizeof(self) - 1) {
        perror("Auto Monitor: executable path");
        return 1;
    }
    self[length] = 0;
    strcpy(root, self);
    for (int depth = 0; depth <= HELPER_DEPTH; ++depth) {
        char *separator = strrchr(root, '/');
        if (!separator) return 1;
        *separator = 0;
    }
    path(loader, sizeof(loader), root, "runtime/x86_64-conda-linux-gnu/sysroot/lib64/ld-linux-x86-64.so.2");
    path(private_lib, sizeof(private_lib), root, "runtime/lib");
    path(libc_lib, sizeof(libc_lib), root, "runtime/x86_64-conda-linux-gnu/sysroot/lib64");
    if (snprintf(libraries, sizeof(libraries), "%s:%s:%s/runtime/x86_64-conda-linux-gnu/sysroot/usr/lib64", private_lib, libc_lib, root) >= (int)sizeof(libraries)) return 1;
#if HELPER_DEPTH
    if (snprintf(program, sizeof(program), "%s.real", self) >= (int)sizeof(program)) return 1;
#else
    path(program, sizeof(program), root, "libexec/auto-monitor-desktop-core");
    /* Avoid the DMA-BUF path on older Linux graphics stacks. Keep an explicit
     * user choice, and leave the WebKit process sandbox enabled. */
    remember("WEBKIT_DISABLE_DMABUF_RENDERER");
    if (!getenv("WEBKIT_DISABLE_DMABUF_RENDERER"))
        setenv("WEBKIT_DISABLE_DMABUF_RENDERER", "1", 0);
    setting("GSETTINGS_SCHEMA_DIR", root, "runtime/share/glib-2.0/schemas");
    setting("GIO_MODULE_DIR", root, "runtime/lib/gio/modules");
    setting("GDK_PIXBUF_MODULE_FILE", root, "runtime/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache");
    setenv("AUTO_MONITOR_GUI_RUNTIME", "1", 1);
    if (!getenv("AUTO_MONITOR_LAUNCHER")) setenv("AUTO_MONITOR_LAUNCHER", self, 1);
#endif
    if (access(loader, X_OK) || access(program, X_OK)) {
        fputs("Auto Monitor: private desktop runtime is missing; rebuild the native distribution\n", stderr);
        return 1;
    }
    char **arguments = calloc((size_t)argc + 5, sizeof(char *));
    if (!arguments) { perror("Auto Monitor"); return 1; }
    arguments[0] = loader;
    arguments[1] = "--library-path";
    arguments[2] = libraries;
    arguments[3] = program;
    for (int index = 1; index < argc; ++index) arguments[index + 3] = argv[index];
    execv(loader, arguments);
    perror("Auto Monitor: native desktop startup");
    free(arguments);
    return 1;
}
