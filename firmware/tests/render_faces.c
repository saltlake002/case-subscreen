// Headless LVGL regression fixture. Same panel geometry, fonts and RGB888 pixels as the UI.
#include <stdio.h>
#ifdef _WIN32
#include <io.h>
#include <fcntl.h>
#endif
#include <string.h>
#include "ui/ui_theme.h"
#include "ui/widgets/ui_dock.h"
#include "ui/face_swiss.h"
#include "ui/face_braun.h"
#include "ui/face_matrix.h"
#include "ui/face_avionics.h"

static uint8_t pixels[UI_SCREEN_W * UI_SCREEN_H * 3];
static unsigned flushes, area_px;
int test_swipe(lv_display_t *disp, uint8_t *pixels, unsigned *area_px);

static void flush(lv_display_t *disp, const lv_area_t *a, uint8_t *buf)
{
    (void)buf;
    ++flushes;
    area_px += lv_area_get_size(a);
    lv_display_flush_ready(disp);
}

static void ignore_click(lv_event_t *e) { (void)e; }

static void sample(telemetry_snapshot_t *s, unsigned step)
{
    if (step == 0) {
        *s = (telemetry_snapshot_t){
            .cpu_short = "9850X3D", .gpu_short = "RX 7800 XT",
            .cpu_full = "RYZEN 7 9850X3D", .gpu_full = "RADEON RX 7800 XT",
            .accent_rgb = 0xe52521, .cpu_alert_c = 82, .gpu_alert_c = 82,
            .config_version = 1, .hist_version = 1, .mode = TELEMETRY_MODE_LIVE,
            .smooth = {.valid = TEL_ALL, .cpu_usage = 44, .cpu_temp = 58, .cpu_clock_mhz = 5180,
                       .cpu_power_w = 64, .gpu_usage = 80, .gpu_temp = 66, .gpu_clock_mhz = 2610,
                       .gpu_power_w = 215, .vram_used_gb = 10.6f, .vram_total_gb = 16,
                       .ram_used_gb = 16.4f, .ram_total_gb = 32, .fps = 148, .fps_1p_low = 118}
        };
        for (int i = 0; i < TELEMETRY_HISTORY_LEN; ++i) {
            s->hist_cpu_usage[i] = (i * 7) % 101;
            s->hist_gpu_usage[i] = (i * 13) % 101;
        }
    }
    switch (step) {
        case 1: break; // repeat, without invalidations
        case 2: s->smooth.fps = 149; s->smooth.cpu_temp = 59; break;
        case 3: s->smooth.ram_used_gb = 18; s->smooth.cpu_power_w = 85;
                s->hist_cpu_usage[59] = 42; ++s->hist_version; break;
        case 4: s->smooth.fps = 0; s->smooth.gpu_temp = 91; break;
        case 5: s->accent_rgb = 0x008acc; ++s->config_version; break;
        case 6: s->smooth = (telemetry_metrics_t){0}; break;
        case 7: s->smooth.valid = TEL_ALL; s->smooth.fps = 99; s->smooth.cpu_temp = 100; break;
        case 8: s->smooth.fps = 100; s->smooth.cpu_temp = 81; break;
    }
    s->raw = s->smooth;
}

// Emit raw frames on stdout so comparisons don't depend on a PNG encoder.
int main(void)
{
    void (*create[])(lv_obj_t *) = {face_swiss_create, face_braun_create, face_matrix_create, face_avionics_create};
    void (*update[])(const telemetry_snapshot_t *) = {face_swiss_update, face_braun_update, face_matrix_update, face_avionics_update};
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    lv_init();
    lv_display_t *disp = lv_display_create(UI_SCREEN_W, UI_SCREEN_H);
    lv_display_set_color_format(disp, LV_COLOR_FORMAT_RGB888);
    lv_display_set_buffers(disp, pixels, NULL, sizeof(pixels), LV_DISPLAY_RENDER_MODE_DIRECT);
    lv_display_set_flush_cb(disp, flush);
    lv_obj_t *screen = lv_screen_active();
    lv_obj_clear_flag(screen, LV_OBJ_FLAG_SCROLLABLE);
    for (int light = 0; light < 2; ++light) {
        ui_theme_set_light(light);
        for (unsigned face = 0; face < 4; ++face) {
            lv_obj_clean(screen);
            lv_obj_set_style_bg_color(screen, UI_COLOR_BG, 0);
            lv_obj_t *page = lv_obj_create(screen);
            lv_obj_set_size(page, UI_SCREEN_W, UI_CONTENT_H);
            lv_obj_set_style_border_width(page, 0, 0);
            lv_obj_set_style_radius(page, 0, 0);
            lv_obj_set_style_pad_all(page, 0, 0);
            lv_obj_clear_flag(page, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
            create[face](page);
            static const char *tabs[] = UI_DOCK_LABELS;
            ui_dock_t dock;
            ui_dock_create(&dock, screen, tabs, ignore_click);
            telemetry_snapshot_t s = {0};
            for (unsigned step = 0; step < 9; ++step) {
                sample(&s, step);
                flushes = area_px = 0;
                update[face](&s);
                // Keep the same page while exercising selection of all five tabs.
                if (step == 0 || step >= 5) {
                    ui_dock_select(&dock, step < 5 ? 0 : step - 4, ui_accent_color(s.accent_rgb));
                }
                lv_refr_now(disp);
                fprintf(stderr, "%d %u %u %u %u\n", light, face, step, flushes, area_px);
                if (fwrite(pixels, sizeof(pixels), 1, stdout) != 1) return 1;
            }
        }
    }
    for (int light = 0; light < 2; ++light) {
        ui_theme_set_light(light);
        int rc = test_swipe(disp, pixels, &area_px);
        if (rc != 0) {
            fprintf(stderr, "swipe failure at line %d px=%u light=%d#", rc, area_px, light);
            return 1;
        }
    }
    return fflush(stdout) == 0 ? 0 : 1;
}
