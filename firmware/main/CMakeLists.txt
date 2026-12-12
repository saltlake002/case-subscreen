idf_component_register(
    SRCS
        "main.c"
        "core/telemetry_store.c"
        "core/brightness_ctrl.c"
        "comm/protocol.c"
        "comm/usb_link.c"
        "comm/usb_ota.c"
        "ui/ui_manager.c"
        "ui/face_swiss.c"
        "ui/face_braun.c"
        "ui/face_matrix.c"
        "ui/face_avionics.c"
        "ui/page_control.c"
        "ui/fonts/font_monolith_144.c"
        "ui/fonts/font_monolith_96.c"
        "ui/fonts/font_monolith_44.c"
    INCLUDE_DIRS "."
    REQUIRES bsp_display bsp_touch nvs_flash esp_timer freertos lvgl esp_lvgl_port esp_tinyusb app_update mbedtls
)
