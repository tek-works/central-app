/* Preloaded by scripts/frame-probe.sh: notes every name any process of the
 * app (the webview's network process included) asks the resolver for. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <netdb.h>
#include <stdio.h>
#include <stdlib.h>

int getaddrinfo(const char *node, const char *service, const struct addrinfo *hints,
                struct addrinfo **res)
{
    static int (*real)(const char *, const char *, const struct addrinfo *, struct addrinfo **);
    const char *path = getenv("TEKWORKS_PROBE_DNS");

    if (!real)
        real = dlsym(RTLD_NEXT, "getaddrinfo");
    if (path && node) {
        FILE *f = fopen(path, "a");
        if (f) {
            fprintf(f, "%s\n", node);
            fclose(f);
        }
    }
    return real(node, service, hints, res);
}
