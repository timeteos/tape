#include <stdio.h>
#include <string.h>
#include <wayland-client.h>

#include "virtual-pointer.h"

static void global(void *data, struct wl_registry *registry, uint32_t name,
                   const char *interface, uint32_t version) {
    struct zwlr_virtual_pointer_manager_v1 **manager = data;
    if (strcmp(interface, zwlr_virtual_pointer_manager_v1_interface.name) == 0) {
        *manager = wl_registry_bind(registry, name,
                                    &zwlr_virtual_pointer_manager_v1_interface, 1);
    }
}

static void global_remove(void *data, struct wl_registry *registry, uint32_t name) {
}

int main(void) {
    struct wl_display *display = wl_display_connect(NULL);
    if (!display) {
        perror("connect to Wayland");
        return 1;
    }

    struct zwlr_virtual_pointer_manager_v1 *manager = NULL;
    struct wl_registry *registry = wl_display_get_registry(display);
    const struct wl_registry_listener listener = {global, global_remove};
    wl_registry_add_listener(registry, &listener, &manager);
    if (wl_display_roundtrip(display) < 0 || !manager) {
        fputs("Wayland virtual pointer protocol unavailable\n", stderr);
        return 1;
    }

    // Keep the seat's pointer capability active for Sway IPC cursor commands.
    zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, NULL);
    while (wl_display_dispatch(display) >= 0) {
    }
    wl_display_disconnect(display);
    return 0;
}
