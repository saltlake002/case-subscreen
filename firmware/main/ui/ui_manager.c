// -*- coding: utf-8 -*-
// Monolith OS v4.0 无顶栏 60Hz 多模态主管理器
// 底部 5 模态 Dock：0=MON(内含 4 套表盘) | 1=AUD(声学频谱+Hi-Fi中控) | 2=GAL | 3=PAD | 4=LIF
// 零设置页：全部系统配置由 PC 端 Monolith Studio 统管；副屏专注展示与高频交互。

#include "ui_manager.h"
#include "bsp_display.h"
#include "bsp_touch.h"
#include "comm/usb_link.h"
#include "core/audio_store.h"
#include "core/brightness_ctrl.h"
#include "core/pad_store.h"
#include "core/telemetry_store.h"
#include "face_avionics.h"
#include "face_braun.h"
#include "face_matrix.h"
#include "face_swiss.h"
#include "mode_audio.h"
#include "mode_gallery.h"
#include "mode_life.h"
#include "mode_pad.h"
#include "ui_theme.h"

#include <math.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>

#include "esp_check.h"
#include "esp_log.h"
#include "esp_lvgl_port.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/portmacro.h"
#include "nvs.h"

#define UI_MODE_COUNT        5
#define UI_WATCHFACE_COUNT   4
#define NVS_NAMESPACE        "subscreen"
#define NVS_KEY_FACE         "face_idx"
#define NVS_KEY_MODE         "mode_idx"
#define NVS_KEY_ACCENT       "accent"
#define NVS_KEY_CPU_ALERT    "cpu_alrt"
#define NVS_KEY_GPU_ALERT    "gpu_alrt"
#define NVS_KEY_ROT180       "rot180"
#define NVS_KEY_LIGHT        "light_th"
#define SAVE_DEBOUNCE_US     1500000LL
#define STATE_TX_DEBOUNCE_US 200000LL
#define OFFLINE_DIM_MS       30000U
#define OFFLINE_SLEEP_MS     180000U
#define OFFLINE_DIM_BL_PCT   8U
#define PIXEL_SHIFT_PERIOD   (10LL * 60LL * 1000000LL)

static const ui_palette_t s_pal_dark = {
    .bg         = 0x000000U,
    .surface    = 0x0B0C0FU,
    .surface_hi = 0x15171CU,
    .rule       = 0x262830U,
    .rule_dim   = 0x17181DU,
    .track      = 0x1A1C22U,
    .dot_off    = 0x111216U,
    .ink        = 0xF5F5F3U,
    .silver     = 0xA4A6AEU,
    .muted      = 0x6A6C74U,
    .dim        = 0x45474FU,
};

static const ui_palette_t s_pal_light = {
    .bg         = 0xFFFFFFU,
    .surface    = 0xF4F5F7U,
    .surface_hi = 0xEAECEF,
    .rule       = 0xD4D6DCU,
    .rule_dim   = 0xE6E8ECU,
    .track      = 0xE2E4E9U,
    .dot_off    = 0xE5E7ECU,
    .ink        = 0x111214U,
    .silver     = 0x4C4E56U,
    .muted      = 0x747780U,
    .dim        = 0x9CA0AAU,
};

static bool s_light_theme = false;

void ui_theme_set_light(bool light) { s_light_theme = light; }
bool ui_theme_is_light(void) { return s_light_theme; }
const ui_palette_t *ui_theme_palette(void) { return s_light_theme ? &s_pal_light : &s_pal_dark; }

static const char *TAG = "ui_manager";
static const char *s_mode_labels[UI_MODE_COUNT] = { "MON", "AUD", "GAL", "PAD", "LIF" };
static const char *s_mode_nums[UI_MODE_COUNT]   = { "01",  "02",  "03",  "04",  "05" };
static const char *s_face_names[UI_WATCHFACE_COUNT] = { "SWISS", "BRAUN", "MATRIX", "AVIONICS" };

static lv_obj_t *s_scr = NULL;
static lv_obj_t *s_top_accent_bar = NULL;
static lv_obj_t *s_tileview = NULL;
static lv_obj_t *s_footer = NULL;
static lv_obj_t *s_tiles[UI_MODE_COUNT] = {0};
static lv_obj_t *s_mon_faces[UI_WATCHFACE_COUNT] = {0};
static lv_obj_t *s_tab_hits[UI_MODE_COUNT] = {0};
static lv_obj_t *s_tab_nums[UI_MODE_COUNT] = {0};
static lv_obj_t *s_tab_lbls[UI_MODE_COUNT] = {0};
static lv_obj_t *s_tab_bars[UI_MODE_COUNT] = {0};

// USB OTA 全屏浮层
static lv_obj_t *s_ota_overlay = NULL;
static lv_obj_t *s_ota_pct_lbl = NULL;
static lv_obj_t *s_ota_status_lbl = NULL;
static lv_obj_t *s_ota_bar_fill = NULL;

static uint8_t s_cur_mode = 0;    // 0=MON, 1=AUD, 2=GAL, 3=PAD, 4=LIF
static uint8_t s_active_face = 0; // 0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS
static bool s_face_dirty = false;
static int64_t s_face_dirty_us = 0;
static bool s_mode_dirty = false;
static int64_t s_mode_dirty_us = 0;
static bool s_theme_dirty = false;
static int64_t s_theme_dirty_us = 0;
static bool s_rot_dirty = false;
static bool s_rot180 = false;
static bool s_light_dirty = false;
static bool s_auto_slept = false;
static bool s_offline_dimmed = false;
static uint8_t s_pre_dim_mode = 0;
static bool s_state_tx_dirty = false;
static int64_t s_state_tx_since_us = 0;
static float s_alert_pulse_phase = 0.0f;
static lv_color_t s_accent_col = {0};

// 跨线程原子请求
static atomic_int s_req_face = -1;
static atomic_int s_req_mode = -1;
static atomic_int s_req_dim = -1;
static bool s_host_dim;
void ui_manager_request_dim(bool dim) { atomic_store(&s_req_dim, dim); }

static void apply_effective_brightness(void)
{
    uint8_t b = brightness_ctrl_get();
    (void)bsp_display_set_brightness(s_host_dim && b > 35 ? 35 : b);
}

static atomic_int s_req_bl = -1;
static atomic_int s_req_sleep = -1;
static atomic_int s_req_rot180 = -1;
static atomic_int s_req_light = -1;
static atomic_int s_req_lock = -1;
static atomic_int s_req_gal_slot = -1;
static atomic_bool s_req_theme_save = false;
static atomic_bool s_req_live_wake = false;

static portMUX_TYPE s_ota_ui_lock = portMUX_INITIALIZER_UNLOCKED;
static bool s_ota_ui_dirty = false;
static bool s_ota_ui_active = false;
static uint8_t s_ota_ui_pct = 0;
static char s_ota_ui_text[64] = {0};

static int64_t s_last_tick_us = 0;
static int64_t s_last_nvs_flush_us = 0;
static int64_t s_last_shift_us = 0;
static uint8_t s_shift_step = 0;
static uint32_t s_last_bg_sync_ver = UINT32_MAX;
static uint32_t s_last_config_ver = UINT32_MAX;

static void send_framed_usb(const char *body)
{
    if (body == NULL || body[0] == '\0') {
        return;
    }
    uint8_t x = 0;
    for (const char *p = body; *p != '\0'; p++) {
        x ^= (uint8_t)(*p);
    }
    char frame[96];
    const int fn = snprintf(frame, sizeof(frame), "$%s*%02X\n", body, (unsigned)x);
    if (fn > 0 && fn < (int)sizeof(frame)) {
        usb_link_send(frame, (size_t)fn);
    }
}

static void on_touch_wake_cb(void)
{
    atomic_store(&s_req_sleep, 2); // Explicit touch, distinct from host wake.
}

static void on_audio_action_cb(const char *action_cmd)
{
    if (action_cmd == NULL || action_cmd[0] == '\0') {
        return;
    }
    char body[72];
    const int n = snprintf(body, sizeof(body), "ACT,%s", action_cmd);
    if (n > 0 && n < (int)sizeof(body)) {
        send_framed_usb(body);
    }
}

bool ui_manager_load_saved_rot180(void)
{
    nvs_handle_t h = 0;
    uint8_t val = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        (void)nvs_get_u8(h, NVS_KEY_ROT180, &val);
        nvs_close(h);
    }
    s_rot180 = (val != 0);
    return s_rot180;
}

static void flush_rot_if_dirty(void)
{
    if (!s_rot_dirty) return;
    s_rot_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, NVS_KEY_ROT180, s_rot180 ? 1U : 0U);
        nvs_commit(h);
        nvs_close(h);
    }
}

static void load_saved_light_theme(void)
{
    nvs_handle_t h = 0;
    uint8_t val = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        (void)nvs_get_u8(h, NVS_KEY_LIGHT, &val);
        nvs_close(h);
    }
    ui_theme_set_light(val != 0);
}

static void flush_light_if_dirty(void)
{
    if (!s_light_dirty) return;
    s_light_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, NVS_KEY_LIGHT, ui_theme_is_light() ? 1U : 0U);
        nvs_commit(h);
        nvs_close(h);
    }
}

static void load_saved_theme(void)
{
    nvs_handle_t h = 0;
    uint32_t accent = TELEMETRY_DEFAULT_ACCENT;
    uint8_t ca = TELEMETRY_DEFAULT_ALERT;
    uint8_t ga = TELEMETRY_DEFAULT_ALERT;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        uint32_t saved_acc = 0;
        if (nvs_get_u32(h, NVS_KEY_ACCENT, &saved_acc) == ESP_OK) {
            accent = saved_acc & 0x00FFFFFFU;
        }
        uint8_t saved_ca = 0;
        if (nvs_get_u8(h, NVS_KEY_CPU_ALERT, &saved_ca) == ESP_OK && saved_ca >= 60 && saved_ca <= 100) {
            ca = saved_ca;
        }
        uint8_t saved_ga = 0;
        if (nvs_get_u8(h, NVS_KEY_GPU_ALERT, &saved_ga) == ESP_OK && saved_ga >= 60 && saved_ga <= 100) {
            ga = saved_ga;
        }
        nvs_close(h);
    }
    telemetry_store_set_theme(accent, ca, ga);
    s_accent_col = ui_accent_color(accent);
}

static void flush_theme_if_dirty(int64_t now_us, const telemetry_snapshot_t *snap)
{
    if (!s_theme_dirty || (now_us - s_theme_dirty_us < SAVE_DEBOUNCE_US)) return;
    s_theme_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u32(h, NVS_KEY_ACCENT, snap->accent_rgb & 0x00FFFFFFU);
        nvs_set_u8(h, NVS_KEY_CPU_ALERT, snap->cpu_alert_c);
        nvs_set_u8(h, NVS_KEY_GPU_ALERT, snap->gpu_alert_c);
        nvs_commit(h);
        nvs_close(h);
    }
}

static uint8_t load_saved_u8(const char *key, uint8_t limit)
{
    nvs_handle_t h = 0;
    uint8_t val = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        if (nvs_get_u8(h, key, &val) != ESP_OK || val >= limit) {
            val = 0;
        }
        nvs_close(h);
    }
    return val;
}

static void flush_face_and_mode_if_dirty(int64_t now_us)
{
    const bool save_face = s_face_dirty && (now_us - s_face_dirty_us >= SAVE_DEBOUNCE_US);
    const bool save_mode = s_mode_dirty && (now_us - s_mode_dirty_us >= SAVE_DEBOUNCE_US);
    if (!save_face && !save_mode) return;

    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        if (save_face) {
            s_face_dirty = false;
            nvs_set_u8(h, NVS_KEY_FACE, s_active_face);
            ESP_LOGI(TAG, "监控表盘 %s 已保存到 NVS", s_face_names[s_active_face]);
        }
        if (save_mode) {
            s_mode_dirty = false;
            nvs_set_u8(h, NVS_KEY_MODE, s_cur_mode);
            ESP_LOGI(TAG, "当前模态 %s 已保存到 NVS", s_mode_labels[s_cur_mode]);
        }
        nvs_commit(h);
        nvs_close(h);
    }
}

static void schedule_state_tx(void)
{
    s_state_tx_dirty = true;
    s_state_tx_since_us = esp_timer_get_time();
}

static void flush_state_tx_if_dirty(int64_t now_us)
{
    if (!s_state_tx_dirty || (now_us - s_state_tx_since_us < STATE_TX_DEBOUNCE_US)) {
        return;
    }
    s_state_tx_dirty = false;
    char body[56];
    const int n = snprintf(body, sizeof(body), "STATE,%u,%u,%u,%u,%u",
                           (unsigned)s_active_face,
                           (unsigned)brightness_ctrl_get(),
                           ui_theme_is_light() ? 1U : 0U,
                           s_rot180 ? 1U : 0U,
                           (unsigned)s_cur_mode);
    if (n > 0 && n < (int)sizeof(body)) {
        send_framed_usb(body);
    }
}

static void apply_rot180_in_lvgl(bool rot180)
{
    if (rot180 == s_rot180) return;
    s_rot180 = rot180;
    s_rot_dirty = true;
    bsp_display_set_rotation_180(rot180);
    bsp_touch_set_rotation_180(rot180);
    if (s_scr != NULL) {
        lv_obj_invalidate(s_scr);
    }
}

static void jump_to_mode(uint8_t mode_idx, lv_anim_enable_t anim, bool mark_dirty);

static void restore_from_offline_dim(void)
{
    if (!s_offline_dimmed) return;
    s_offline_dimmed = false;
    apply_effective_brightness();
    if (s_pre_dim_mode < UI_MODE_COUNT && s_cur_mode != s_pre_dim_mode) {
        jump_to_mode(s_pre_dim_mode, LV_ANIM_OFF, false);
    }
}

static void apply_sleep_in_lvgl(bool sleep, bool is_auto)
{
    if (sleep) {
        s_auto_slept = is_auto;
        bsp_touch_set_sleep_intercept(true, on_touch_wake_cb);
        (void)bsp_display_set_sleep(true);
    } else {
        s_auto_slept = false;
        bsp_touch_set_sleep_intercept(false, NULL);
        (void)bsp_display_set_sleep(false);
        restore_from_offline_dim();
        if (s_scr != NULL) {
            lv_obj_invalidate(s_scr);
        }
    }
}

static void apply_mon_face_visibility(uint8_t face_idx, bool mark_dirty)
{
    if (face_idx >= UI_WATCHFACE_COUNT) return;
    if (mark_dirty && face_idx != s_active_face) {
        s_face_dirty = true;
        s_face_dirty_us = esp_timer_get_time();
    }
    s_active_face = face_idx;
    for (uint8_t i = 0; i < UI_WATCHFACE_COUNT; i++) {
        if (s_mon_faces[i] == NULL) continue;
        if (i == face_idx) {
            lv_obj_clear_flag(s_mon_faces[i], LV_OBJ_FLAG_HIDDEN);
        } else {
            lv_obj_add_flag(s_mon_faces[i], LV_OBJ_FLAG_HIDDEN);
        }
    }
}

static void update_nav_indicators(uint8_t mode_idx, bool mark_dirty)
{
    if (mark_dirty && mode_idx != s_cur_mode) {
        s_mode_dirty = true;
        s_mode_dirty_us = esp_timer_get_time();
    }
    s_cur_mode = mode_idx;
    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        const bool active = (i == mode_idx);
        lv_obj_set_style_bg_opa(s_tab_hits[i], LV_OPA_TRANSP, 0);
        lv_obj_set_style_text_color(s_tab_nums[i], active ? s_accent_col : UI_COLOR_DIM, 0);
        lv_obj_set_style_text_color(s_tab_lbls[i], active ? UI_COLOR_WHITE : UI_COLOR_MUTED, 0);
        lv_obj_set_style_bg_color(s_tab_bars[i], active ? s_accent_col : UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(s_tab_bars[i], active ? LV_OPA_COVER : LV_OPA_TRANSP, 0);
    }
}

static void jump_to_mode(uint8_t mode_idx, lv_anim_enable_t anim, bool mark_dirty)
{
    if (mode_idx >= UI_MODE_COUNT) return;
    lv_tileview_set_tile_by_index(s_tileview, mode_idx, 0, anim);
    update_nav_indicators(mode_idx, mark_dirty);
}

static void on_tile_changed(lv_event_t *e)
{
    (void)e;
    lv_obj_t *active = lv_tileview_get_tile_active(s_tileview);
    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        if (s_tiles[i] == active) {
            const uint8_t prev = s_cur_mode;
            update_nav_indicators(i, true);
            if (i != prev) {
                schedule_state_tx();
            }
            break;
        }
    }
}

static void on_nav_btn_clicked(lv_event_t *e)
{
    const uint8_t idx = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    if (idx == 0 && s_cur_mode == 0) {
        // 已处于 MON 模态时再次点按 MON，便捷顺手轮切 4 套表盘并同步回电脑 Studio
        const uint8_t next_face = (uint8_t)((s_active_face + 1U) % UI_WATCHFACE_COUNT);
        apply_mon_face_visibility(next_face, true);
        schedule_state_tx();
        return;
    }
    const uint8_t prev = s_cur_mode;
    jump_to_mode(idx, LV_ANIM_ON, true);
    if (idx != prev) {
        schedule_state_tx();
    }
}

static void on_pad_toggle_theme_cb(void)
{
    // 2/3 表示本地触控触发，下一帧重建主题并回传 $STATE 给 PC
    atomic_store(&s_req_light, ui_theme_is_light() ? 2 : 3);
}

static void on_pad_sleep_now_cb(void)
{
    atomic_store(&s_req_sleep, 1);
}

static void populate_all_modes(void)
{
    // Tile 0: MON 模态，内嵌 4 套完整表盘容器（仅当前激活表盘可见，零重建瞬切）
    lv_obj_set_style_bg_color(s_tiles[0], UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_tiles[0], LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(s_tiles[0], 0, 0);
    lv_obj_clear_flag(s_tiles[0], LV_OBJ_FLAG_SCROLLABLE);

    for (uint8_t i = 0; i < UI_WATCHFACE_COUNT; i++) {
        lv_obj_t *cont = lv_obj_create(s_tiles[0]);
        lv_obj_set_pos(cont, 0, 0);
        lv_obj_set_size(cont, UI_SCREEN_W, UI_CONTENT_H);
        lv_obj_set_style_bg_color(cont, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(cont, LV_OPA_COVER, 0);
        lv_obj_set_style_border_width(cont, 0, 0);
        lv_obj_set_style_radius(cont, 0, 0);
        lv_obj_set_style_pad_all(cont, 0, 0);
        lv_obj_clear_flag(cont, LV_OBJ_FLAG_SCROLLABLE);
        s_mon_faces[i] = cont;
    }

    face_swiss_create(s_mon_faces[0]);
    face_braun_create(s_mon_faces[1]);
    lv_obj_set_style_pad_top(s_mon_faces[0], 36, 0);
    lv_obj_set_style_pad_top(s_mon_faces[1], 36, 0);
    face_matrix_create(s_mon_faces[2]);
    face_avionics_create(s_mon_faces[3]);
    apply_mon_face_visibility(s_active_face, false);

    // Tile 1: AUD 声学频谱仪 + Hi-Fi 媒体中控
    mode_audio_create(s_tiles[1], on_audio_action_cb);

    // Tile 2: GAL 7MB 艺术画廊 + 瑞士机械翻页钟
    mode_gallery_create(s_tiles[2]);

    // Tile 3: PAD 工业 Macro Pad + 机械番茄钟
    const mode_pad_callbacks_t pad_cbs = {
        .on_action = on_audio_action_cb,
        .on_toggle_theme = on_pad_toggle_theme_cb,
        .on_sleep_now = on_pad_sleep_now_cb,
    };
    mode_pad_create(s_tiles[3], &pad_cbs);

    // Tile 4: LIF 60Hz 像素生态 + 物理粒子
    mode_life_create(s_tiles[4]);
}

static void apply_light_theme_in_lvgl(bool light, bool notify_host)
{
    if (light == ui_theme_is_light()) return;
    ui_theme_set_light(light);
    s_light_dirty = true;
    if (notify_host) {
        schedule_state_tx();
    }

    telemetry_snapshot_t snap = {0};
    telemetry_store_get_snapshot(&snap);
    audio_snapshot_t audio = {0};
    audio_store_get_snapshot(&audio);
    pad_status_t pad = {0};
    pad_store_get(&pad);
    s_accent_col = ui_accent_color(snap.accent_rgb);

    if (s_scr != NULL) {
        lv_obj_set_style_bg_color(s_scr, UI_COLOR_BG, 0);
    }
    if (s_tileview != NULL) {
        lv_obj_set_style_bg_color(s_tileview, UI_COLOR_BG, 0);
    }
    if (s_footer != NULL) {
        lv_obj_set_style_bg_color(s_footer, UI_COLOR_BG, 0);
        lv_obj_set_style_border_color(s_footer, UI_COLOR_RULE, 0);
        for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
            if (s_tab_hits[i] != NULL) {
                lv_obj_set_style_border_color(s_tab_hits[i], UI_COLOR_RULE_DIM, 0);
            }
        }
    }

    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        if (s_tiles[i] != NULL) {
            lv_obj_clean(s_tiles[i]);
        }
    }
    memset(s_mon_faces, 0, sizeof(s_mon_faces));
    populate_all_modes();
    update_nav_indicators(s_cur_mode, false);

    s_last_bg_sync_ver = UINT32_MAX;
    s_last_config_ver = UINT32_MAX;
    face_swiss_update(&snap);
    face_braun_update(&snap);
    face_matrix_update(&snap);
    face_avionics_update(&snap);
    mode_audio_update(&audio, &snap);
    mode_gallery_update(&snap);
    mode_pad_update(&pad, &snap);
    mode_life_update(&snap);

    if (s_scr != NULL) {
        lv_obj_invalidate(s_scr);
    }
    ESP_LOGI(TAG, "已切换主题为 %s", light ? "白色 (Gallery White #FFFFFF)" : "纯黑 (#000000)");
}

static void create_ota_overlay(lv_obj_t *scr)
{
    s_ota_overlay = lv_obj_create(scr);
    lv_obj_set_size(s_ota_overlay, UI_SCREEN_W, UI_SCREEN_H);
    lv_obj_set_pos(s_ota_overlay, 0, 0);
    lv_obj_set_style_bg_color(s_ota_overlay, lv_color_hex(0x000000), 0);
    lv_obj_set_style_bg_opa(s_ota_overlay, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ota_overlay, 0, 0);
    lv_obj_set_style_radius(s_ota_overlay, 0, 0);
    lv_obj_set_style_pad_all(s_ota_overlay, 0, 0);
    lv_obj_clear_flag(s_ota_overlay, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN);

    lv_obj_t *hdr = ui_create_label(s_ota_overlay, "MONOLITH // USB OTA", &lv_font_montserrat_16, lv_color_hex(0x78787C), 4);
    lv_obj_align(hdr, LV_ALIGN_CENTER, 0, -160);

    s_ota_pct_lbl = ui_create_label(s_ota_overlay, "0%", &font_monolith_144, lv_color_hex(0xF5F5F3), 0);
    lv_obj_set_style_text_letter_space(s_ota_pct_lbl, -4, 0);
    lv_obj_align(s_ota_pct_lbl, LV_ALIGN_CENTER, 0, -30);

    lv_obj_t *track = lv_obj_create(s_ota_overlay);
    lv_obj_set_size(track, 340, 8);
    lv_obj_align(track, LV_ALIGN_CENTER, 0, 96);
    lv_obj_set_style_bg_color(track, lv_color_hex(0x1C1C1E), 0);
    lv_obj_set_style_bg_opa(track, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(track, 0, 0);
    lv_obj_set_style_radius(track, 0, 0);
    lv_obj_set_style_pad_all(track, 0, 0);

    s_ota_bar_fill = lv_obj_create(track);
    lv_obj_set_size(s_ota_bar_fill, 0, 8);
    lv_obj_set_pos(s_ota_bar_fill, 0, 0);
    lv_obj_set_style_bg_color(s_ota_bar_fill, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ota_bar_fill, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ota_bar_fill, 0, 0);
    lv_obj_set_style_radius(s_ota_bar_fill, 0, 0);

    s_ota_status_lbl = ui_create_label(s_ota_overlay, "PREPARING...", &lv_font_montserrat_16, lv_color_hex(0xA0A09E), 2);
    lv_obj_align(s_ota_status_lbl, LV_ALIGN_CENTER, 0, 146);

    lv_obj_t *warn = ui_create_label(s_ota_overlay, "DO NOT UNPLUG USB CABLE", &lv_font_montserrat_14, lv_color_hex(0x525256), 3);
    lv_obj_align(warn, LV_ALIGN_CENTER, 0, 210);
}

static void sync_ota_overlay_if_dirty(void)
{
    bool dirty = false, active = false;
    uint8_t pct = 0;
    char text[64] = {0};

    portENTER_CRITICAL(&s_ota_ui_lock);
    if (s_ota_ui_dirty) {
        dirty = true;
        s_ota_ui_dirty = false;
        active = s_ota_ui_active;
        pct = s_ota_ui_pct;
        memcpy(text, s_ota_ui_text, sizeof(text));
    }
    portEXIT_CRITICAL(&s_ota_ui_lock);

    if (!dirty || s_ota_overlay == NULL) return;

    if (active) {
        if (bsp_display_is_sleeping()) {
            apply_sleep_in_lvgl(false, false);
        }
        lv_obj_clear_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN);
        lv_obj_move_foreground(s_ota_overlay);
        char pbuf[16];
        snprintf(pbuf, sizeof(pbuf), "%u%%", pct);
        ui_label_set_text_if_changed(s_ota_pct_lbl, pbuf);
        ui_label_set_text_if_changed(s_ota_status_lbl, text[0] ? text : "UPDATING...");
        ui_set_bar_if_changed(s_ota_bar_fill, (int32_t)((uint32_t)pct * 340U / 100U), s_accent_col);
    } else {
        lv_obj_add_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN);
    }
}

static void update_active_mon_face(const telemetry_snapshot_t *snap)
{
    switch (s_active_face) {
        case 0: face_swiss_update(snap);    break;
        case 1: face_braun_update(snap);    break;
        case 2: face_matrix_update(snap);   break;
        default: face_avionics_update(snap); break;
    }
}

static atomic_bool s_tick_seen;
bool ui_manager_tick_seen(void) { return atomic_load(&s_tick_seen); }

static void ui_tick_timer_cb(lv_timer_t *timer)
{
    if (!atomic_load(&s_tick_seen)) atomic_store(&s_tick_seen, true);
    (void)timer;
    const int64_t now = esp_timer_get_time();
    const float dt = (s_last_tick_us > 0) ? ((float)(now - s_last_tick_us) / 1000000.0f) : 0.0167f;
    s_last_tick_us = now;

    // 1. 优先消费 OTA 进度浮层
    sync_ota_overlay_if_dirty();
    if (s_ota_overlay != NULL && !lv_obj_has_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN)) {
        return;
    }

    // 2. 消费跨线程控制请求
    const int rsleep = atomic_exchange(&s_req_sleep, -1);
    static int64_t touch_until_us;
    if (rsleep == 2) touch_until_us = now + 30000000LL;
    if (rsleep >= 0 && rsleep <= 2) {
        apply_sleep_in_lvgl(rsleep == 1, false);
    } else if (atomic_exchange(&s_req_live_wake, false) && bsp_display_is_sleeping() && s_auto_slept) {
        apply_sleep_in_lvgl(false, false);
    }
    const int rrot = atomic_exchange(&s_req_rot180, -1);
    if (rrot == 0 || rrot == 1) {
        apply_rot180_in_lvgl(rrot == 1);
    }
    const int rlight = atomic_exchange(&s_req_light, -1);
    if (rlight >= 0 && rlight <= 3) {
        apply_light_theme_in_lvgl((rlight & 1) != 0, rlight >= 2);
    }
    const int rlock = atomic_exchange(&s_req_lock, -1);
    if (rlock == 0 || rlock == 1) {
        bsp_touch_set_locked(rlock == 1);
    }
    const int rface = atomic_exchange(&s_req_face, -1);
    if (rface >= 0 && rface < UI_WATCHFACE_COUNT) {
        apply_mon_face_visibility((uint8_t)rface, true);
        if (s_cur_mode != 0) {
            jump_to_mode(0, LV_ANIM_ON, true);
        }
    }
    const int rmode = atomic_exchange(&s_req_mode, -1);
    if (rmode >= 0 && rmode < UI_MODE_COUNT) {
        jump_to_mode((uint8_t)rmode, LV_ANIM_ON, true);
    }
    const int rgal = atomic_exchange(&s_req_gal_slot, -1);
    if ((rgal >= 0 && rgal < (int)GALLERY_MAX_SLOTS) || rgal == (int)GALLERY_CLIP_SLOT) {
        mode_gallery_show_slot((uint8_t)rgal);
        jump_to_mode(2, LV_ANIM_ON, true);
        schedule_state_tx();
    }
    const int rb = atomic_exchange(&s_req_bl, -1);
    const int dim = atomic_exchange(&s_req_dim, -1);
    if (dim >= 0) s_host_dim = dim != 0;
    if (rb >= 0 && rb <= 100 && rb != brightness_ctrl_get()) {
        brightness_ctrl_set((uint8_t)rb);
    }
    if ((dim >= 0 || rb >= 0) && !s_offline_dimmed) apply_effective_brightness();
    if (atomic_exchange(&s_req_theme_save, false)) {
        s_theme_dirty = true;
        s_theme_dirty_us = now;
    }

    flush_state_tx_if_dirty(now);

    if (bsp_display_is_sleeping()) {
        if (now - s_last_nvs_flush_us >= 1000000LL) {
            s_last_nvs_flush_us = now;
            brightness_ctrl_flush_if_dirty();
            flush_face_and_mode_if_dirty(now);
            flush_rot_if_dirty();
            flush_light_if_dirty();
        }
        return;
    }

    // 3. 推进监控、番茄钟与音频 60Hz 本地插值
    telemetry_store_tick(dt);
    telemetry_snapshot_t snap = {0};
    telemetry_store_get_snapshot(&snap);

    mode_pad_tick(dt);
    pad_status_t pad = {0};
    pad_store_get(&pad);

    audio_store_tick(dt, snap.mode == TELEMETRY_MODE_DEMO);
    audio_snapshot_t audio = {0};
    audio_store_get_snapshot(&audio);

    if (s_cur_mode == 4) {
        mode_life_tick(dt, &snap);
    }

    // 两级 PC 离线守护：断连 30s 平滑降暗切夜间翻页钟（不写 NVS）；断连 180s 彻底息屏防烧屏；PC 回连秒醒
    if (snap.mode == TELEMETRY_MODE_LIVE && s_offline_dimmed) {
        restore_from_offline_dim();
    } else if (snap.mode == TELEMETRY_MODE_OFFLINE && !snap.demo_forced && now >= touch_until_us) {
        if (snap.age_ms >= OFFLINE_SLEEP_MS) {
            apply_sleep_in_lvgl(true, true);
            return;
        } else if (snap.age_ms >= OFFLINE_DIM_MS && !s_offline_dimmed) {
            s_offline_dimmed = true;
            s_pre_dim_mode = s_cur_mode;
            (void)bsp_display_set_brightness(OFFLINE_DIM_BL_PCT);
            if (s_cur_mode != 2) {
                jump_to_mode(2, LV_ANIM_ON, false);
            }
        }
    }

    const bool cfg_changed = (snap.config_version != s_last_config_ver);
    if (cfg_changed) {
        s_last_config_ver = snap.config_version;
        s_accent_col = ui_accent_color(snap.accent_rgb);
        update_nav_indicators(s_cur_mode, false);
    }

    // 顶部 2px 状态光带：高温红警或番茄钟到点 60Hz 呼吸 > LIVE 信号色 > 离线暗灰
    const bool thermal_alert = telemetry_hot(&snap) || mode_pad_pomodoro_alarming();
    if (thermal_alert) {
        s_alert_pulse_phase += dt * 5.0f;
        if (s_alert_pulse_phase > 6.2831853f) s_alert_pulse_phase -= 6.2831853f;
        const lv_opa_t opa = (lv_opa_t)(90.0f + 165.0f * (0.5f + 0.5f * sinf(s_alert_pulse_phase)));
        ui_set_bg_color_if_changed(s_top_accent_bar, UI_COLOR_RED);
        lv_obj_set_style_bg_opa(s_top_accent_bar, opa, 0);
    } else {
        s_alert_pulse_phase = 0.0f;
        if (lv_obj_get_style_bg_opa(s_top_accent_bar, 0) != LV_OPA_COVER) {
            lv_obj_set_style_bg_opa(s_top_accent_bar, LV_OPA_COVER, 0);
        }
        ui_set_bg_color_if_changed(s_top_accent_bar,
                                   (snap.mode == TELEMETRY_MODE_LIVE) ? s_accent_col : UI_COLOR_RULE);
    }

    // 4. 当前激活模态 60Hz 刷新；后台模态随 1Hz 历史步进同步
    const bool sync_bg = cfg_changed || (snap.hist_version != s_last_bg_sync_ver);
    if (sync_bg) {
        s_last_bg_sync_ver = snap.hist_version;
        face_swiss_update(&snap);
        face_braun_update(&snap);
        face_matrix_update(&snap);
        face_avionics_update(&snap);
        mode_audio_update(&audio, &snap);
        mode_gallery_update(&snap);
        mode_pad_update(&pad, &snap);
        if (s_cur_mode == 4 || cfg_changed) {
            mode_life_update(&snap);
        }
    } else {
        switch (s_cur_mode) {
            case 0: update_active_mon_face(&snap);     break;
            case 1: mode_audio_update(&audio, &snap);  break;
            case 2: mode_gallery_update(&snap);        break;
            case 3: mode_pad_update(&pad, &snap);      break;
            default: mode_life_update(&snap);          break;
        }
    }

    // 5. 每 10 分钟执行 ±1px 无感防液晶残影微移
    if (now - s_last_shift_us >= PIXEL_SHIFT_PERIOD) {
        s_last_shift_us = now;
        static const int8_t dx_tbl[8] = { 0, 1, 1, 0, -1, -1, -1, 0 };
        static const int8_t dy_tbl[8] = { 0, 0, 1, 1, 1, 0, -1, -1 };
        s_shift_step = (uint8_t)((s_shift_step + 1U) & 7U);
        lv_obj_set_pos(s_tileview, dx_tbl[s_shift_step], UI_HEADER_H + dy_tbl[s_shift_step]);
    }

    // 6. 每秒检查 NVS 防抖落盘
    if (now - s_last_nvs_flush_us >= 1000000LL) {
        s_last_nvs_flush_us = now;
        brightness_ctrl_flush_if_dirty();
        flush_face_and_mode_if_dirty(now);
        flush_theme_if_dirty(now, &snap);
        flush_rot_if_dirty();
        flush_light_if_dirty();
    }
}

esp_err_t ui_manager_init(lv_display_t *disp)
{
    ESP_RETURN_ON_FALSE(disp != NULL, ESP_ERR_INVALID_ARG, TAG, "disp 为空");
    ESP_RETURN_ON_FALSE(lvgl_port_lock(0), ESP_FAIL, TAG, "获取 LVGL 锁失败");

    const uint8_t init_face = load_saved_u8(NVS_KEY_FACE, UI_WATCHFACE_COUNT);
    const uint8_t init_mode = load_saved_u8(NVS_KEY_MODE, UI_MODE_COUNT);
    load_saved_light_theme();
    load_saved_theme();
    s_active_face = init_face;
    s_cur_mode = init_mode;

    s_scr = lv_display_get_screen_active(disp);
    lv_obj_set_style_bg_color(s_scr, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_scr, LV_OPA_COVER, 0);
    lv_obj_clear_flag(s_scr, LV_OBJ_FLAG_SCROLLABLE);

    // 1. 全屏无顶栏 5 模态横向滑动容器（440x1844）
    s_tileview = lv_tileview_create(s_scr);
    lv_obj_set_size(s_tileview, UI_SCREEN_W, UI_CONTENT_H);
    lv_obj_set_pos(s_tileview, 0, UI_HEADER_H);
    lv_obj_set_style_bg_color(s_tileview, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_tileview, LV_OPA_COVER, 0);
    lv_obj_set_scrollbar_mode(s_tileview, LV_SCROLLBAR_MODE_OFF);
    lv_obj_add_event_cb(s_tileview, on_tile_changed, LV_EVENT_VALUE_CHANGED, NULL);

    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        lv_dir_t dir = LV_DIR_NONE;
        if (i > 0) dir |= LV_DIR_LEFT;
        if (i < UI_MODE_COUNT - 1) dir |= LV_DIR_RIGHT;
        s_tiles[i] = lv_tileview_add_tile(s_tileview, i, 0, dir);
    }

    populate_all_modes();

    // 2. 顶部 2px 极简状态光带
    s_top_accent_bar = lv_obj_create(s_scr);
    lv_obj_set_size(s_top_accent_bar, UI_SCREEN_W, 2);
    lv_obj_set_pos(s_top_accent_bar, 0, 0);
    lv_obj_set_style_bg_color(s_top_accent_bar, s_accent_col, 0);
    lv_obj_set_style_bg_opa(s_top_accent_bar, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_top_accent_bar, 0, 0);
    lv_obj_set_style_radius(s_top_accent_bar, 0, 0);
    lv_obj_clear_flag(s_top_accent_bar, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    // 3. 底部 5-Mode Dock（MON / AUD / GAL / PAD / LIF）
    s_footer = lv_obj_create(s_scr);
    lv_obj_set_size(s_footer, UI_SCREEN_W, UI_FOOTER_H);
    lv_obj_set_pos(s_footer, 0, UI_SCREEN_H - UI_FOOTER_H);
    lv_obj_set_style_bg_color(s_footer, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_footer, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(s_footer, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(s_footer, 1, 0);
    lv_obj_set_style_border_side(s_footer, LV_BORDER_SIDE_TOP, 0);
    lv_obj_set_style_radius(s_footer, 0, 0);
    lv_obj_set_style_pad_all(s_footer, 0, 0);
    lv_obj_clear_flag(s_footer, LV_OBJ_FLAG_SCROLLABLE);

    const int32_t tab_w = UI_SCREEN_W / UI_MODE_COUNT; // 88px
    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        lv_obj_t *hit = lv_button_create(s_footer);
        lv_obj_set_size(hit, tab_w, UI_FOOTER_H);
        lv_obj_set_pos(hit, i * tab_w, 0);
        lv_obj_set_style_bg_color(hit, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(hit, LV_OPA_TRANSP, 0);
        lv_obj_set_style_border_width(hit, i > 0 ? 1 : 0, 0);
        lv_obj_set_style_border_side(hit, LV_BORDER_SIDE_LEFT, 0);
        lv_obj_set_style_border_color(hit, UI_COLOR_RULE_DIM, 0);
        lv_obj_set_style_radius(hit, 0, 0);
        lv_obj_set_style_shadow_width(hit, 0, 0);
        lv_obj_set_style_pad_all(hit, 0, 0);
        lv_obj_add_event_cb(hit, on_nav_btn_clicked, LV_EVENT_CLICKED, (void *)(uintptr_t)i);
        s_tab_hits[i] = hit;

        s_tab_bars[i] = lv_obj_create(hit);
        lv_obj_set_size(s_tab_bars[i], tab_w - 16, 3);
        lv_obj_set_style_radius(s_tab_bars[i], 0, 0);
        lv_obj_set_style_border_width(s_tab_bars[i], 0, 0);
        lv_obj_set_style_bg_color(s_tab_bars[i], UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(s_tab_bars[i], LV_OPA_TRANSP, 0);
        lv_obj_clear_flag(s_tab_bars[i], LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
        lv_obj_align(s_tab_bars[i], LV_ALIGN_TOP_MID, 0, 0);

        s_tab_nums[i] = ui_create_label(hit, s_mode_nums[i], &lv_font_montserrat_14, UI_COLOR_DIM, 1);
        lv_obj_align(s_tab_nums[i], LV_ALIGN_TOP_MID, 0, 14);

        s_tab_lbls[i] = ui_create_label(hit, s_mode_labels[i], &lv_font_montserrat_16, UI_COLOR_MUTED, 2);
        lv_obj_align(s_tab_lbls[i], LV_ALIGN_BOTTOM_MID, 0, -14);
    }

    // 4. 全屏 USB OTA 升级进度浮层
    create_ota_overlay(s_scr);

    telemetry_snapshot_t init_snap = {0};
    telemetry_store_get_snapshot(&init_snap);
    audio_snapshot_t init_audio = {0};
    audio_store_get_snapshot(&init_audio);
    pad_status_t init_pad = {0};
    pad_store_get(&init_pad);
    face_swiss_update(&init_snap);
    face_braun_update(&init_snap);
    face_matrix_update(&init_snap);
    face_avionics_update(&init_snap);
    mode_audio_update(&init_audio, &init_snap);
    mode_gallery_update(&init_snap);
    mode_pad_update(&init_pad, &init_snap);
    mode_life_update(&init_snap);
    s_last_bg_sync_ver = init_snap.hist_version;
    s_last_config_ver = init_snap.config_version;

    jump_to_mode(init_mode, LV_ANIM_OFF, false);

    s_last_tick_us = esp_timer_get_time();
    s_last_shift_us = s_last_tick_us;
    if (lv_timer_create(ui_tick_timer_cb, 16, NULL) == NULL) {
        lvgl_port_unlock();
        return ESP_ERR_NO_MEM;
    }

    lvgl_port_unlock();
    return ESP_OK;
}

void ui_manager_request_face(uint8_t face_idx)
{
    if (face_idx < UI_WATCHFACE_COUNT) {
        atomic_store(&s_req_face, (int)face_idx);
    }
}

void ui_manager_request_mode(uint8_t mode_idx)
{
    if (mode_idx < UI_MODE_COUNT) {
        atomic_store(&s_req_mode, (int)mode_idx);
    }
}

void ui_manager_request_brightness(uint8_t percent)
{
    if (percent <= 100) {
        atomic_store(&s_req_bl, (int)percent);
    }
}

void ui_manager_notify_theme_changed(void)
{
    atomic_store(&s_req_theme_save, true);
}

void ui_manager_request_sleep(bool sleep)
{
    atomic_store(&s_req_sleep, sleep ? 1 : 0);
}

void ui_manager_request_rot180(bool rot180)
{
    atomic_store(&s_req_rot180, rot180 ? 1 : 0);
}

void ui_manager_request_light_theme(bool light)
{
    atomic_store(&s_req_light, light ? 1 : 0);
}

void ui_manager_request_touch_lock(bool locked)
{
    atomic_store(&s_req_lock, locked ? 1 : 0);
}

void ui_manager_set_ota_progress(bool active, uint8_t pct, const char *status_text)
{
    portENTER_CRITICAL(&s_ota_ui_lock);
    s_ota_ui_active = active;
    s_ota_ui_pct = pct > 100 ? 100 : pct;
    if (status_text != NULL) {
        strncpy(s_ota_ui_text, status_text, sizeof(s_ota_ui_text) - 1);
        s_ota_ui_text[sizeof(s_ota_ui_text) - 1] = '\0';
    } else {
        s_ota_ui_text[0] = '\0';
    }
    s_ota_ui_dirty = true;
    portEXIT_CRITICAL(&s_ota_ui_lock);
}

void ui_manager_notify_poster_uploaded(uint8_t slot)
{
    if (slot < GALLERY_MAX_SLOTS || slot == GALLERY_CLIP_SLOT) {
        atomic_store(&s_req_gal_slot, (int)slot);
    }
}

void ui_manager_notify_live_rx(void)
{
    atomic_store(&s_req_live_wake, true);
}
