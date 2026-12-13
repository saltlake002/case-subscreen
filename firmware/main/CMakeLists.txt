idf_component_register(
    SRCS
        "main.c"
        "core/telemetry_store.c"
        "core/ai_store.c"
        "core/audio_store.c"
        "core/pad_store.c"
        "core/gallery_store.c"
        "core/brightness_ctrl.c"
        "comm/protocol.c"
        "comm/usb_link.c"
        "comm/usb_ota.c"
        "ui/ui_manager.c"
        "ui/ui_theme.c"
        "ui/widgets/ui_base.c"
        "ui/widgets/ui_dock.c"
        "ui/widgets/ui_dots.c"
        "ui/widgets/ui_meter.c"
        "ui/widgets/ui_scope.c"
        "ui/widgets/ui_power.c"
        "ui/face_swiss.c"
        "ui/face_braun.c"
        "ui/face_matrix.c"
        "ui/face_avionics.c"
        "ui/mode_audio.c"
        "ui/mode_gallery.c"
        "ui/mode_ai_beacon.c"
        "ui/mode_ai_stats.c"
        "ui/fonts/font_monolith_144.c"
        "ui/fonts/font_monolith_96.c"
        "ui/fonts/font_monolith_44.c"
        "ui/fonts/font_monolith_28.c"
        "ui/fonts/font_monolith_24.c"
        "ui/fonts/font_monolith_20.c"
        "ui/fonts/font_monolith_16.c"
        "ui/fonts/font_monolith_14.c"
    INCLUDE_DIRS "."
    REQUIRES bsp_display bsp_touch nvs_flash esp_timer esp_mm freertos lvgl esp_tinyusb app_update mbedtls fatfs esp_driver_jpeg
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
