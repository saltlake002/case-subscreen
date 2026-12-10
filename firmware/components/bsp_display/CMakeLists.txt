idf_component_register(
    SRCS "src/bsp_display.c"
    INCLUDE_DIRS "include"
    REQUIRES esp_lcd esp_lcd_fl7703 esp_driver_gpio esp_driver_ledc esp_driver_ppa esp_hw_support esp_mm esp_timer freertos lvgl esp_lvgl_port
)
