// RGB888 DIRECT buffer. Simulate DMA copy-back, not the PSRAM or PPA hardware.
#include "ui/ui_snapshot.h"
#include "ui/ui_theme.h"
#include "ui/mode_ai_beacon.h"
#include "ui/mode_ai_stats.h"
#include <string.h>

#define CHECK(c) do { if (!(c)) return __LINE__; } while (0)
#define BYTES (UI_SCREEN_W * UI_CONTENT_H * 3)
#define SKIP (UI_SCREEN_W * UI_ACCENT_H * 3)
static uint8_t saved[BYTES] __attribute__((aligned(128)));

void ai_store_ack_local(void) {} // UI-only test, never sends USB actions

static bool matches_redraw(lv_display_t *disp, uint8_t *pixels)
{
    memcpy(saved, pixels, BYTES);
    lv_obj_invalidate(lv_screen_active());
    lv_refr_now(disp);
    return !memcmp(saved, pixels, BYTES);
}

int test_swipe(lv_display_t *disp, uint8_t *pixels, unsigned *area_px)
{
    lv_obj_t *screen = lv_screen_active();
    lv_obj_clean(screen);
    lv_obj_t *tv = lv_tileview_create(screen);
    lv_obj_set_size(tv, UI_SCREEN_W, UI_CONTENT_H);
    lv_obj_set_scrollbar_mode(tv, LV_SCROLLBAR_MODE_OFF);
    lv_obj_t *pages[2];
    for (int i = 0; i < 2; i++) {
        lv_obj_t *tile = lv_tileview_add_tile(tv, i, 0, LV_DIR_HOR);
        lv_obj_set_style_pad_all(tile, 0, 0);
        lv_obj_t *page = pages[i] = lv_obj_create(tile);
        lv_obj_set_size(page, UI_SCREEN_W, UI_CONTENT_H);
        lv_obj_set_style_bg_color(page, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(page, LV_OPA_COVER, 0);
        lv_obj_set_style_pad_all(page, 0, 0);
        lv_obj_set_style_radius(page, 0, 0);
        lv_obj_set_style_border_width(page, 0, 0);
        lv_obj_clear_flag(page, LV_OBJ_FLAG_SCROLLABLE);
    }
    mode_ai_beacon_create(pages[0], NULL);
    mode_ai_stats_create(pages[1]);
    ai_snapshot_t ai = {.version = 1, .has_live = true, .usage_mask = 7};
    telemetry_snapshot_t tel = {.accent_rgb = 0xe52521};
    ai.beacon_state = ai.agy_state = ai.codex_state = AI_STATE_WORKING;
    mode_ai_beacon_tick(0.016f, &ai);
    mode_ai_beacon_update(&ai, &tel);
    ai.quotas[0].rem_pct = 92;
    ai.periods[0].total_k = 123456;
    mode_ai_stats_update(&ai, &tel);
    lv_refr_now(disp);
    ai.version++;
    ai.beacon_state = ai.agy_state = ai.codex_state = AI_STATE_STANDBY;
    mode_ai_beacon_tick(0.016f, &ai);
    mode_ai_beacon_update(&ai, &tel);
    lv_refr_now(disp);
    CHECK(matches_redraw(disp, pixels));

    lv_draw_buf_t buf;
    lv_draw_buf_init(&buf, UI_SCREEN_W, UI_CONTENT_H, LV_COLOR_FORMAT_RGB888,
                     UI_SCREEN_W * 3, saved, BYTES);
    lv_draw_buf_set_flag(&buf, LV_IMAGE_FLAGS_MODIFIABLE);
    for (int y = 0; y < UI_CONTENT_H; y += 128) {
        CHECK(ui_snapshot_band(pages[1], &buf, y, 128));
    }
    // Only the model changes offscreen. Widget state stays at the captured revision.
    ai.version++;
    ai.quotas[0].rem_pct = 12;
    ai.periods[0].total_k = 999999;
    lv_obj_set_pos(tv, 1, 1);
    lv_refr_now(disp);
    lv_display_enable_invalidation(disp, false);
    lv_obj_add_flag(pages[0], LV_OBJ_FLAG_HIDDEN);
    lv_obj_add_flag(pages[1], LV_OBJ_FLAG_HIDDEN);
    lv_obj_scroll_to_x(tv, UI_SCREEN_W, LV_ANIM_OFF);
    lv_obj_update_layout(tv);
    lv_display_enable_invalidation(disp, true);
    lv_refr_now(disp);
    memcpy(pixels + SKIP, saved + SKIP, BYTES - SKIP);
    ui_snapshot_reveal(tv, pages, 2, 0, 0);
    lv_area_t bar = {0, 0, UI_SCREEN_W - 1, UI_ACCENT_H - 1};
    lv_obj_invalidate_area(screen, &bar);
    *area_px = 0;
    lv_refr_now(disp);
    CHECK(*area_px == UI_SCREEN_W * UI_ACCENT_H);
    mode_ai_stats_update(&ai, &tel);
    lv_refr_now(disp);
    CHECK(matches_redraw(disp, pixels));
    return 0;
}
