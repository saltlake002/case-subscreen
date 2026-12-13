idf_component_register(
    SRCS
        "main.c"
        "core/telemetry_store.c"
        "core/audio_store.c"
        "core/pad_store.c"
        "core/gallery_store.c"
        "core/brightness_ctrl.c"
        "comm/protocol.c"
        "comm/usb_link.c"
        "comm/usb_ota.c"
        "ui/ui_manager.c"
        "ui/face_swiss.c"
        "ui/face_braun.c"
        "ui/face_matrix.c"
        "ui/face_avionics.c"
        "ui/mode_audio.c"
        "ui/mode_gallery.c"
        "ui/mode_pad.c"
        "ui/mode_life.c"
        "ui/fonts/font_monolith_144.c"
        "ui/fonts/font_monolith_96.c"
        "ui/fonts/font_monolith_44.c"
    INCLUDE_DIRS "."
    REQUIRES bsp_display bsp_touch nvs_flash esp_timer freertos lvgl esp_lvgl_port esp_tinyusb app_update mbedtls fatfs esp_driver_jpeg
)

# Pre-build static glyph audit: fail fast if any UI string uses a glyph missing from its LVGL font
if(NOT CMAKE_BUILD_EARLY_EXPANSION)
    add_custom_target(monolith_glyph_audit ALL
        COMMAND ${PYTHON} "${CMAKE_CURRENT_LIST_DIR}/../tools/check_lvgl_glyphs.py"
        COMMENT "Auditing LVGL font glyph coverage across firmware/main/ui/*.c"
        VERBATIM
    )
    add_dependencies(${COMPONENT_LIB} monolith_glyph_audit)
endif()
