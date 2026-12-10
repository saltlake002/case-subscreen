idf_component_register(
    SRCS "src/bsp_touch.c"
    INCLUDE_DIRS "include"
    REQUIRES bsp_display esp_driver_i2c esp_driver_gpio esp_rom freertos lvgl esp_lvgl_port
)
