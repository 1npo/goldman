// A virtual pointer for the UI harness (scripts/ui-harness.sh): headless sway has no
// pointer device, so this makes one through zwlr_virtual_pointer_v1 and keeps it for as
// long as it runs. It reads commands from stdin, one per line:
//   extent W H            the output size, for absolute motion (set before any move)
//   move X Y              put the pointer at X,Y (output pixels)
//   click [left|right]    press and release
//   down / up             press and release separately
//   scroll N              N wheel notches down (negative: up)
//   hscroll N             N wheel notches right
//   sleep MS
// Connects to $WAYLAND_DISPLAY, which the harness always sets to its own headless sway.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <wayland-client.h>
#include "vptr-protocol.h"

static struct wl_seat *seat;
static struct zwlr_virtual_pointer_manager_v1 *manager;
static struct wl_display *display;
static unsigned ex = 1400, ey = 900;

static void global(void *d, struct wl_registry *r, uint32_t name, const char *iface, uint32_t v) {
    if (!strcmp(iface, "wl_seat") && !seat) seat = wl_registry_bind(r, name, &wl_seat_interface, 1);
    else if (!strcmp(iface, zwlr_virtual_pointer_manager_v1_interface.name))
        manager = wl_registry_bind(r, name, &zwlr_virtual_pointer_manager_v1_interface, 1);
}
static void remove_(void *d, struct wl_registry *r, uint32_t n) {}
static const struct wl_registry_listener listener = {global, remove_};

static uint32_t now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
static void ms(int n) { usleep(n * 1000); }

int main(void) {
    display = wl_display_connect(NULL);
    if (!display) { fprintf(stderr, "vptr: cannot connect to the display\n"); return 1; }
    struct wl_registry *reg = wl_display_get_registry(display);
    wl_registry_add_listener(reg, &listener, NULL);
    wl_display_roundtrip(display);
    if (!manager) { fprintf(stderr, "vptr: no zwlr_virtual_pointer_manager_v1\n"); return 1; }
    struct zwlr_virtual_pointer_v1 *p = zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, seat);
    wl_display_roundtrip(display);
    char line[256];
    while (fgets(line, sizeof line, stdin)) {
        char cmd[32] = "", arg[32] = "";
        int a = 0, b = 0, c = 0, d = 0;
        sscanf(line, "%31s %d %d", cmd, &a, &b);
        sscanf(line, "%*s %31s", arg);
        if (!strcmp(cmd, "extent")) { ex = a; ey = b; }
        else if (!strcmp(cmd, "move")) {
            zwlr_virtual_pointer_v1_motion_absolute(p, now(), a, b, ex, ey);
            zwlr_virtual_pointer_v1_frame(p);
        } else if (!strcmp(cmd, "click") || !strcmp(cmd, "down") || !strcmp(cmd, "up")) {
            uint32_t button = !strcmp(arg, "right") ? 0x111 : 0x110;
            if (strcmp(cmd, "up")) { zwlr_virtual_pointer_v1_button(p, now(), button, 1); zwlr_virtual_pointer_v1_frame(p); }
            if (!strcmp(cmd, "click")) { wl_display_flush(display); ms(60); }
            if (strcmp(cmd, "down")) { zwlr_virtual_pointer_v1_button(p, now(), button, 0); zwlr_virtual_pointer_v1_frame(p); }
        } else if (!strcmp(cmd, "scroll") || !strcmp(cmd, "hscroll")) {
            uint32_t axis = cmd[0] == 'h' ? 1 : 0;
            int n = a < 0 ? -a : a, dir = a < 0 ? -1 : 1;
            for (int i = 0; i < n; i++) {
                zwlr_virtual_pointer_v1_axis_source(p, 0);
                zwlr_virtual_pointer_v1_axis_discrete(p, now(), axis, wl_fixed_from_int(dir * 15), dir);
                zwlr_virtual_pointer_v1_frame(p);
                wl_display_flush(display); ms(30);
            }
        } else if (!strcmp(cmd, "sleep")) ms(a);
        (void)c; (void)d;
        wl_display_roundtrip(display);
    }
    zwlr_virtual_pointer_v1_destroy(p);
    wl_display_roundtrip(display);
    return 0;
}
