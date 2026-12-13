// -*- coding: utf-8 -*-
// 极简低耦合 Monolith v4.0 协议解析器（零堆分配）
//
// 协议格式（UTF-8 ASCII 行，以 \n 结束，*XX 为 '$' 之后到 '*' 之前字节的 8 位 XOR 十六进制校验）：
//   1. 硬件监控帧：
//      $M,cpu_u,cpu_t,cpu_f,cpu_p,gpu_u,gpu_t,gpu_f,gpu_p,vram_u,vram_t,ram_u,ram_t,fps,fps1*XX\n
//   2. 远程调光：
//      $B,60*XX\n
//   3. 监控表盘选择（0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS，自动切至 MON 模态）：
//      $P,1*XX\n
//   4. 底部 5 模态切换（0=MON, 1=AUD, 2=GAL, 3=PAD, 4=LIF）：
//      $MODE,1*XX\n
//   5. 主题信号色与温控红警阈值同步（6 位 RGB 十六进制 + CPU/GPU 阈值 60..100）：
//      $C,E52521,82,82*XX\n
//   6. 硬件铭牌同步：
//      $N,9850X3D,RYZEN 7 9850X3D,RX 7800 XT,RADEON RX 7800 XT*XX\n
//   7. 电源、方向、明暗主题与触控锁控制：
//      $S,SLEEP*XX\n / $S,WAKE*XX\n / $S,ROT,0|1*XX\n / $S,LIGHT,0|1*XX\n / $S,LOCK,0|1*XX\n
//   8. 声学 32 段频谱 + 双声道电平 + 主音量：
//      $A,<32_base36_bins>,<peakL_0..100>,<peakR_0..100>,<vol_0..100>,<mute_0|1>*XX\n
//   9. 媒体正在播放元数据：
//      $MEDIA,<playing_0|1>,<pos_sec>,<dur_sec>,<title>|<artist>|<source>*XX\n
//  10. 免拔线 USB 高速 OTA：
//      $OTA_BEGIN,<size_bytes>,<sha256_64hex>*XX\n
//  11. 设备握手探测与性能诊断：
//      $PING\n -> $PONG,case-subscreen,440x1920,v4.0,<ota_slot>\n
//      $PERF\n -> $PERF,i2c=...,tpus=...,frames=...,wait=...,ppa=...,enter=...,land=...,hit=...,miss=...\n

#include "protocol.h"
#include "bsp_display.h"
#include "bsp_touch.h"
#include "usb_ota.h"
#include "core/ai_store.h"
#include "core/audio_store.h"
#include "core/gallery_store.h"
#include "core/pad_store.h"
#include "core/telemetry_store.h"
#include "ui/ui_manager.h"

#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "esp_app_desc.h"
#include "esp_log.h"

static const char *TAG = "protocol";

#define LINE_BUF_MAX 256

static protocol_callbacks_t s_cbs = {0};
static char s_line[LINE_BUF_MAX];
static size_t s_pos = 0;

static int hex_nibble(char c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    return -1;
}

static int b36_digit(char c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'A' && c <= 'Z') return c - 'A' + 10;
    if (c >= 'a' && c <= 'z') return c - 'a' + 10;
    return -1;
}

static bool verify_and_strip_checksum(char *payload)
{
    char *star = strrchr(payload, '*');
    if (star == NULL) {
        return true;
    }
    const int hi = hex_nibble(star[1]);
    const int lo = (hi >= 0) ? hex_nibble(star[2]) : -1;
    if (hi < 0 || lo < 0 || star[3] != '\0') {
        return false;
    }
    const uint8_t expect = (uint8_t)((hi << 4) | lo);
    uint8_t calc = 0;
    for (const char *p = payload; p < star; p++) {
        calc ^= (uint8_t)(*p);
    }
    if (calc != expect) {
        return false;
    }
    *star = '\0';
    return true;
}

static bool parse_float_fields(const char *s, float *out, int count)
{
    const char *p = s;
    for (int i = 0; i < count; i++) {
        if (*p == '\0') {
            return false;
        }
        char *end = NULL;
        const float val = strtof(p, &end);
        if (end == p || !isfinite(val)) {
            return false;
        }
        out[i] = val;
        if (i < count - 1) {
            if (*end != ',') {
                return false;
            }
            p = end + 1;
        } else if (*end != '\0') {
            return false;
        }
    }
    return true;
}

static bool parse_long_strict(const char *s, long *out)
{
    if (s == NULL || *s == '\0') {
        return false;
    }
    char *end = NULL;
    const long v = strtol(s, &end, 10);
    if (end == s || *end != '\0') {
        return false;
    }
    *out = v;
    return true;
}

static bool parse_theme_cmd(const char *s, uint32_t *out_rgb, uint8_t *out_cpu, uint8_t *out_gpu)
{
    uint32_t rgb = 0;
    for (int i = 0; i < 6; i++) {
        const int nib = hex_nibble(s[i]);
        if (nib < 0) {
            return false;
        }
        rgb = (rgb << 4) | (uint32_t)nib;
    }
    if (s[6] != ',') {
        return false;
    }
    char *end1 = NULL;
    const long ca = strtol(s + 7, &end1, 10);
    if (end1 == s + 7 || *end1 != ',') {
        return false;
    }
    long ga = 0;
    if (!parse_long_strict(end1 + 1, &ga)) {
        return false;
    }
    if (ca < 60 || ca > 100 || ga < 60 || ga > 100) {
        return false;
    }
    *out_rgb = rgb;
    *out_cpu = (uint8_t)ca;
    *out_gpu = (uint8_t)ga;
    return true;
}

static bool parse_u64_field(const char **pp, char delim, uint64_t *out)
{
    if (pp == NULL || *pp == NULL || **pp == '\0') return false;
    char *end = NULL;
    const unsigned long long v = strtoull(*pp, &end, 10);
    if (end == *pp) return false;
    if (delim == '\0') {
        if (*end != '\0') return false;
        *pp = end;
    } else {
        if (*end != delim) return false;
        *pp = end + 1;
    }
    *out = (uint64_t)v;
    return true;
}

static bool parse_i64_field(const char **pp, char delim, int64_t *out)
{
    if (pp == NULL || *pp == NULL || **pp == '\0') return false;
    char *end = NULL;
    const long long v = strtoll(*pp, &end, 10);
    if (end == *pp) return false;
    if (delim == '\0') {
        if (*end != '\0') return false;
        *pp = end;
    } else {
        if (*end != delim) return false;
        *pp = end + 1;
    }
    *out = (int64_t)v;
    return true;
}

static bool parse_ai_beacon_cmd(char *s)
{
    // <state>,<active>,<run_s>,<agy_st>,<agy_age>,<cdx_st>,<cdx_age>,<today_k>,<cost_c>,<agy_m>|<cdx_m>|<head>
    const char *p = s;
    uint64_t st = 0, act = 0, run_s = 0, agy_st = 0, agy_age = 0, cdx_st = 0, cdx_age = 0, tok_k = 0, cost_c = 0;
    if (!parse_u64_field(&p, ',', &st) || !parse_u64_field(&p, ',', &act) ||
        !parse_u64_field(&p, ',', &run_s) || !parse_u64_field(&p, ',', &agy_st) ||
        !parse_u64_field(&p, ',', &agy_age) || !parse_u64_field(&p, ',', &cdx_st) ||
        !parse_u64_field(&p, ',', &cdx_age) || !parse_u64_field(&p, ',', &tok_k) ||
        !parse_u64_field(&p, ',', &cost_c)) {
        return false;
    }
    char *rest = (char *)p;
    char *sep1 = strchr(rest, '|');
    char *sep2 = sep1 ? strchr(sep1 + 1, '|') : NULL;
    if (sep1 == NULL || sep2 == NULL) return false;
    *sep1 = '\0';
    *sep2 = '\0';
    ai_store_push_beacon((uint8_t)st, (uint8_t)act, (uint32_t)run_s,
                         (uint8_t)agy_st, (uint32_t)agy_age,
                         (uint8_t)cdx_st, (uint32_t)cdx_age,
                         tok_k, (uint32_t)cost_c,
                         rest, sep1 + 1, sep2 + 1);
    return true;
}

static bool parse_ai_quota_cmd(char *s)
{
    // <slot>,<provider>,<rem_pct>,<pace_pct>,<reset_str>,<label>
    const char *p = s;
    uint64_t slot = 0, prov = 0;
    int64_t rem = -1, pace = -1;
    if (!parse_u64_field(&p, ',', &slot) || !parse_u64_field(&p, ',', &prov) ||
        !parse_i64_field(&p, ',', &rem) || !parse_i64_field(&p, ',', &pace)) {
        return false;
    }
    if (slot >= AI_QUOTA_SLOTS) return false;
    char *rst = (char *)p;
    char *comma = strchr(rst, ',');
    if (comma == NULL) return false;
    *comma = '\0';
    ai_store_push_quota((uint8_t)slot, (uint8_t)prov, (int8_t)rem, (int8_t)pace, rst, comma + 1);
    return true;
}

static bool parse_ai_usage_cmd(const char *s)
{
    // <period>,<total_k>,<agy_k>,<cdx_k>,<in_k>,<cache_k>,<out_k>,<sessions>,<cost_c>,<saved_c>
    const char *p = s;
    uint64_t per = 0, tot = 0, agy = 0, cdx = 0, inp = 0, cac = 0, outp = 0, sess = 0, cost = 0, saved = 0;
    if (!parse_u64_field(&p, ',', &per) || !parse_u64_field(&p, ',', &tot) ||
        !parse_u64_field(&p, ',', &agy) || !parse_u64_field(&p, ',', &cdx) ||
        !parse_u64_field(&p, ',', &inp) || !parse_u64_field(&p, ',', &cac) ||
        !parse_u64_field(&p, ',', &outp) || !parse_u64_field(&p, ',', &sess) ||
        !parse_u64_field(&p, ',', &cost) || !parse_u64_field(&p, '\0', &saved)) {
        return false;
    }
    if (per >= AI_PERIOD_COUNT) return false;
    ai_store_push_usage((uint8_t)per, tot, agy, cdx, inp, cac, outp,
                        (uint32_t)sess, (uint32_t)cost, (uint32_t)saved);
    return true;
}

static bool parse_ai_model_cmd(char *s)
{
    // <idx>,<provider>,<tok_k>,<cost_c>,<pct>,<name>
    const char *p = s;
    uint64_t idx = 0, prov = 0, tok = 0, cost = 0, pct = 0;
    if (!parse_u64_field(&p, ',', &idx) || !parse_u64_field(&p, ',', &prov) ||
        !parse_u64_field(&p, ',', &tok) || !parse_u64_field(&p, ',', &cost) ||
        !parse_u64_field(&p, ',', &pct)) {
        return false;
    }
    if (idx >= AI_MODEL_SLOTS) return false;
    ai_store_push_model((uint8_t)idx, (uint8_t)prov, tok, (uint32_t)cost, (uint8_t)pct, p);
    return true;
}

static bool parse_ai_hist_cmd(char *s)
{
    // <30_agy_b36>,<30_cdx_b36>,<98_heat_0to4>,<m0>,<m1>,<m2>,<m3>
    char *c1 = strchr(s, ',');
    char *c2 = c1 ? strchr(c1 + 1, ',') : NULL;
    char *c3 = c2 ? strchr(c2 + 1, ',') : NULL;
    char *c4 = c3 ? strchr(c3 + 1, ',') : NULL;
    char *c5 = c4 ? strchr(c4 + 1, ',') : NULL;
    char *c6 = c5 ? strchr(c5 + 1, ',') : NULL;
    if (!c1 || !c2 || !c3 || !c4 || !c5 || !c6) return false;
    *c1 = '\0'; *c2 = '\0'; *c3 = '\0'; *c4 = '\0'; *c5 = '\0'; *c6 = '\0';
    if (strlen(s) != AI_CURVE_DAYS || strlen(c1 + 1) != AI_CURVE_DAYS || strlen(c2 + 1) != AI_HEAT_DAYS) {
        return false;
    }
    uint8_t agy[AI_CURVE_DAYS], cdx[AI_CURVE_DAYS], heat[AI_HEAT_DAYS];
    for (uint32_t i = 0; i < AI_CURVE_DAYS; i++) {
        const int a = b36_digit(s[i]);
        const int b = b36_digit(c1[1 + i]);
        if (a < 0 || b < 0) return false;
        agy[i] = (uint8_t)a;
        cdx[i] = (uint8_t)b;
    }
    for (uint32_t i = 0; i < AI_HEAT_DAYS; i++) {
        const char ch = c2[1 + i];
        if (ch < '0' || ch > '4') return false;
        heat[i] = (uint8_t)(ch - '0');
    }
    ai_store_push_hist(agy, cdx, heat, c3 + 1, c4 + 1, c5 + 1, c6 + 1);
    return true;
}

static bool parse_audio_cmd(const char *s)
{
    // <32_base36_bins>,<peakL>,<peakR>,<vol>,<mute>
    uint8_t bins[AUDIO_BAND_COUNT];
    for (int i = 0; i < AUDIO_BAND_COUNT; i++) {
        const int d = b36_digit(s[i]);
        if (d < 0) {
            return false;
        }
        bins[i] = (uint8_t)d;
    }
    if (s[AUDIO_BAND_COUNT] != ',') {
        return false;
    }
    const char *p = s + AUDIO_BAND_COUNT + 1;
    char *end = NULL;
    const long pl = strtol(p, &end, 10);
    if (end == p || *end != ',') return false;
    p = end + 1;
    const long pr = strtol(p, &end, 10);
    if (end == p || *end != ',') return false;
    p = end + 1;
    const long vol = strtol(p, &end, 10);
    if (end == p || *end != ',') return false;
    long muted = 0;
    if (!parse_long_strict(end + 1, &muted)) return false;

    if (pl < 0 || pl > 100 || pr < 0 || pr > 100 || vol < 0 || vol > 100 || (muted != 0 && muted != 1)) {
        return false;
    }
    audio_store_push_spectrum(bins, (uint8_t)pl, (uint8_t)pr, (uint8_t)vol, muted == 1);
    return true;
}

static bool parse_media_cmd(char *s)
{
    // <playing>,<pos_sec>,<dur_sec>,<title>|<artist>|<source>
    char *end = NULL;
    const long playing = strtol(s, &end, 10);
    if (end == s || *end != ',' || (playing != 0 && playing != 1)) return false;
    char *p = end + 1;
    const long pos = strtol(p, &end, 10);
    if (end == p || *end != ',' || pos < 0) return false;
    p = end + 1;
    const long dur = strtol(p, &end, 10);
    if (end == p || *end != ',' || dur < 0) return false;

    char *title = end + 1;
    char *bar1 = strchr(title, '|');
    if (bar1 == NULL) return false;
    *bar1 = '\0';
    char *artist = bar1 + 1;
    char *bar2 = strchr(artist, '|');
    const char *source = "WASAPI";
    if (bar2 != NULL) {
        *bar2 = '\0';
        source = bar2 + 1;
    }
    audio_store_push_media(playing == 1, (uint32_t)pos, (uint32_t)dur, title, artist, source);
    return true;
}

static bool parse_time_cmd(const char *s)
{
    // <YYYY>,<MM>,<DD>,<HH>,<MM>,<SS>,<WDAY>
    long v[7] = {0};
    const char *p = s;
    for (int i = 0; i < 7; i++) {
        char *end = NULL;
        v[i] = strtol(p, &end, 10);
        if (end == p) return false;
        if (i < 6) {
            if (*end != ',') return false;
            p = end + 1;
        } else if (*end != '\0') {
            return false;
        }
    }
    gallery_store_set_time((uint16_t)v[0], (uint8_t)v[1], (uint8_t)v[2],
                           (uint8_t)v[3], (uint8_t)v[4], (uint8_t)v[5], (uint8_t)v[6]);
    return true;
}

static bool parse_pad_cmd(char *s)
{
    // <mic_muted_0|1|2_unknown>,<high_perf_0|1>,<audio_out_short>
    char *end = NULL;
    const long mic = strtol(s, &end, 10);
    if (end == s || *end != ',' || (mic < 0 || mic > 2)) return false;
    char *p = end + 1;
    const long pwr = strtol(p, &end, 10);
    if (end == p || *end != ',' || (pwr != 0 && pwr != 1)) return false;
    pad_store_push_status(mic != 2, mic == 1, pwr == 1, end + 1);
    return true;
}

static bool parse_pad_cfg_cmd(char *s)
{
    // <slot_0..9>,<custom_0|1>,<title>|<sublabel>
    char *end = NULL;
    const long slot = strtol(s, &end, 10);
    if (end == s || *end != ',' || slot < 0 || slot >= (long)PAD_SLOT_COUNT) return false;
    char *p = end + 1;
    const long custom = strtol(p, &end, 10);
    if (end == p || *end != ',' || (custom != 0 && custom != 1)) return false;
    char *title = end + 1;
    char *bar = strchr(title, '|');
    const char *sub = "";
    if (bar != NULL) {
        *bar = '\0';
        sub = bar + 1;
    }
    pad_store_set_slot_label((uint8_t)slot, title, sub, custom == 1);
    return true;
}

static void handle_line(char *line)
{
    if (line[0] != '$') {
        return;
    }
    char *body = line + 1;
    if (!verify_and_strip_checksum(body)) {
        telemetry_store_record_rx_error();
        return;
    }

    if (strcmp(body, "PING") == 0) {
        if (!usb_ota_boot_ready()) return;
        if (s_cbs.on_reply != NULL) {
            char pong[72];
            const esp_app_desc_t *desc = esp_app_get_description();
            const int n = snprintf(pong, sizeof(pong),
                                   "$PONG,case-subscreen,440x1920,v4.0-%02X%02X%02X,%s,M2\n",
                                   desc ? desc->app_elf_sha256[0] : 0,
                                   desc ? desc->app_elf_sha256[1] : 0,
                                   desc ? desc->app_elf_sha256[2] : 0,
                                   usb_ota_running_partition_label());
            if (n > 0) {
                s_cbs.on_reply(pong, (size_t)n);
            }
        }
        return;
    }

    if (strcmp(body, "PERF") == 0) {
        if (s_cbs.on_reply != NULL) {
            bsp_touch_perf_t tp = {0};
            bsp_display_perf_t dp = {0};
            ui_manager_perf_t up = {0};
            bsp_touch_get_perf(&tp);
            bsp_display_get_perf(&dp);
            ui_manager_get_perf(&up);
            char resp[288];
            const int n = snprintf(
                resp, sizeof(resp),
                "$PERF,i2c=%lu,int=%lu,poll=%lu,tpus=%lu/%lu,tperr=%lu,chk=%u,"
                "frames=%lu,dur=%lu,wait=%lu,ppa=%lu,fmax=%lu,fail=%lu,cap=%lu,rst=%lu,invpx=%lu,"
                "enter=%lu,snap=%lu,land=%lu,hit=%lu,miss=%lu,shift=%u,slots=%u\n",
                (unsigned long)tp.i2c_khz,
                (unsigned long)tp.int_reads,
                (unsigned long)tp.poll_reads,
                (unsigned long)tp.avg_read_us,
                (unsigned long)tp.max_read_us,
                (unsigned long)tp.err_reads,
                tp.has_chksum ? 1U : 0U,
                (unsigned long)dp.swipe_frames,
                (unsigned long)dp.swipe_dur_ms,
                (unsigned long)dp.swipe_avg_wait_us,
                (unsigned long)dp.swipe_avg_ppa_us,
                (unsigned long)dp.swipe_max_frame_us,
                (unsigned long)dp.swipe_fail_cnt,
                (unsigned long)dp.capture_last_us,
                (unsigned long)dp.restore_last_us,
                (unsigned long)dp.swipe_max_inv_px,
                (unsigned long)up.last_enter_us,
                (unsigned long)up.last_snap_us,
                (unsigned long)up.last_land_us,
                (unsigned long)up.prewarm_hits,
                (unsigned long)up.sync_misses,
                (unsigned)up.shift_step,
                (unsigned)up.slots_ready);
            if (n > 0 && n < (int)sizeof(resp)) {
                s_cbs.on_reply(resp, (size_t)n);
            }
        }
        return;
    }

    if (!strcmp(body, "DIM,0") || !strcmp(body, "DIM,1")) {
        if (s_cbs.on_dim_req) s_cbs.on_dim_req(body[4] == '1');
        return;
    }

    const bool extended = strncmp(body, "M2,", 3) == 0;
    if (extended || strncmp(body, "M,", 2) == 0) {
        char *fields = body + 2;
        long mask = TEL_ALL;
        if (extended) {
            char *comma = strchr(body + 3, ',');
            if (comma) *comma = 0;
            if (!comma || !parse_long_strict(body + 3, &mask) || mask < 0 || mask > TEL_ALL) {
                telemetry_store_record_rx_error();
                return;
            }
            fields = comma + 1;
        }
        float v[14] = {0};
        if (!parse_float_fields(fields, v, 14)) {
            telemetry_store_record_rx_error();
            return;
        }
        const telemetry_metrics_t m = {
            .valid = (uint16_t)mask,
            .cpu_usage     = v[0],
            .cpu_temp      = v[1],
            .cpu_clock_mhz = v[2],
            .cpu_power_w   = v[3],
            .gpu_usage     = v[4],
            .gpu_temp      = v[5],
            .gpu_clock_mhz = v[6],
            .gpu_power_w   = v[7],
            .vram_used_gb  = v[8],
            .vram_total_gb = v[9],
            .ram_used_gb   = v[10],
            .ram_total_gb  = v[11],
            .fps           = v[12],
            .fps_1p_low    = v[13],
        };
        telemetry_store_push_live(&m);
        if (s_cbs.on_live_rx != NULL) {
            s_cbs.on_live_rx();
        }
        return;
    }

    if (body[0] == 'A' && body[1] == ',') {
        if (!parse_audio_cmd(body + 2)) {
            telemetry_store_record_rx_error();
        }
        return;
    }

    if (strncmp(body, "MEDIA,", 6) == 0) {
        if (!parse_media_cmd(body + 6)) {
            telemetry_store_record_rx_error();
        }
        return;
    }

    if (strncmp(body, "AI_BEACON,", 10) == 0) {
        if (!parse_ai_beacon_cmd(body + 10)) telemetry_store_record_rx_error();
        return;
    }
    if (strncmp(body, "AI_QUOTA,", 9) == 0) {
        if (!parse_ai_quota_cmd(body + 9)) telemetry_store_record_rx_error();
        return;
    }
    if (strncmp(body, "AI_USAGE,", 9) == 0) {
        if (!parse_ai_usage_cmd(body + 9)) telemetry_store_record_rx_error();
        return;
    }
    if (strncmp(body, "AI_MODEL,", 9) == 0) {
        if (!parse_ai_model_cmd(body + 9)) telemetry_store_record_rx_error();
        return;
    }
    if (strncmp(body, "AI_HIST,", 8) == 0) {
        if (!parse_ai_hist_cmd(body + 8)) telemetry_store_record_rx_error();
        return;
    }

    if (strncmp(body, "PAD,", 4) == 0) {
        if (!parse_pad_cmd(body + 4)) {
            telemetry_store_record_rx_error();
        }
        return;
    }

    if (strncmp(body, "PAD_CFG,", 8) == 0) {
        if (!parse_pad_cfg_cmd(body + 8)) {
            telemetry_store_record_rx_error();
        }
        return;
    }

    if (strncmp(body, "ART_PUT,", 8) == 0) {
        long sz = 0;
        if (!parse_long_strict(body + 8, &sz) || sz <= 0) {
            telemetry_store_record_rx_error();
            return;
        }
        (void)audio_store_rx_begin_art((uint32_t)sz);
        return;
    }

    if (strcmp(body, "ART_CLR") == 0) {
        audio_store_clear_art();
        return;
    }

    if (strncmp(body, "NP_BMP,", 7) == 0) {
        char *p = body + 7;
        char *end = NULL;
        const long w = strtol(p, &end, 10);
        if (end == p || *end != ',') { telemetry_store_record_rx_error(); return; }
        p = end + 1;
        const long h = strtol(p, &end, 10);
        if (end == p || *end != ',') { telemetry_store_record_rx_error(); return; }
        long sz = 0;
        if (!parse_long_strict(end + 1, &sz) || w <= 0 || h <= 0 || sz <= 0) {
            telemetry_store_record_rx_error();
            return;
        }
        (void)audio_store_rx_begin_np_bmp((uint16_t)w, (uint16_t)h, (uint32_t)sz);
        return;
    }

    if (strcmp(body, "NP_CLR") == 0) {
        audio_store_clear_np_bmp();
        return;
    }

    if (strncmp(body, "CLIP_PUT,", 9) == 0) {
        char *p_sz = body + 9;
        char *comma = strchr(p_sz, ',');
        if (comma == NULL) {
            telemetry_store_record_rx_error();
            return;
        }
        *comma = '\0';
        long sz = 0;
        if (!parse_long_strict(p_sz, &sz) || sz <= 0) {
            telemetry_store_record_rx_error();
            return;
        }
        if (s_cbs.on_gal_put != NULL) {
            s_cbs.on_gal_put(GALLERY_CLIP_SLOT, (uint32_t)sz, comma + 1);
        }
        return;
    }

    if (strcmp(body, "CLIP_DEL") == 0) {
        gallery_store_delete_slot(GALLERY_CLIP_SLOT);
        return;
    }

    if (strncmp(body, "TIME,", 5) == 0) {
        if (!parse_time_cmd(body + 5)) {
            telemetry_store_record_rx_error();
        }
        return;
    }

    if (strncmp(body, "GAL_PUT,", 8) == 0) {
        char *p_slot = body + 8;
        char *c1 = strchr(p_slot, ',');
        char *c2 = (c1 != NULL) ? strchr(c1 + 1, ',') : NULL;
        if (c1 == NULL || c2 == NULL) {
            telemetry_store_record_rx_error();
            return;
        }
        *c1 = '\0';
        *c2 = '\0';
        long slot = 0, sz = 0;
        if (!parse_long_strict(p_slot, &slot) || slot < 0 || slot >= (long)GALLERY_MAX_SLOTS ||
            !parse_long_strict(c1 + 1, &sz) || sz <= 0) {
            telemetry_store_record_rx_error();
            return;
        }
        if (s_cbs.on_gal_put != NULL) {
            s_cbs.on_gal_put((uint8_t)slot, (uint32_t)sz, c2 + 1);
        }
        return;
    }

    if (strncmp(body, "GAL_DEL,", 8) == 0) {
        long slot = 0;
        if (!parse_long_strict(body + 8, &slot) || slot < 0 || slot >= (long)GALLERY_MAX_SLOTS) {
            telemetry_store_record_rx_error();
            return;
        }
        gallery_store_delete_slot((uint8_t)slot);
        return;
    }

    if (strcmp(body, "GAL_LIST") == 0) {
        gallery_store_list();
        return;
    }

    if (strcmp(body, "GAL_CLEAR") == 0) {
        gallery_store_clear_all();
        return;
    }

    if (strncmp(body, "MODE,", 5) == 0) {
        long mode = 0;
        if (!parse_long_strict(body + 5, &mode) || mode < 0 || mode > 4) {
            telemetry_store_record_rx_error();
            return;
        }
        if (s_cbs.on_mode_req != NULL) {
            s_cbs.on_mode_req((uint8_t)mode);
        }
        return;
    }

    if (body[0] == 'B' && body[1] == ',') {
        long pct = 0;
        if (!parse_long_strict(body + 2, &pct) || pct < 0 || pct > 100) {
            telemetry_store_record_rx_error();
            return;
        }
        if (s_cbs.on_brightness_req != NULL) {
            s_cbs.on_brightness_req((uint8_t)pct);
        }
        return;
    }

    if (body[0] == 'P' && body[1] == ',') {
        long face = 0;
        if (!parse_long_strict(body + 2, &face) || face < 0 || face > 3) {
            telemetry_store_record_rx_error();
            return;
        }
        if (s_cbs.on_page_req != NULL) {
            s_cbs.on_page_req((uint8_t)face);
        }
        return;
    }

    if (body[0] == 'C' && body[1] == ',') {
        uint32_t rgb = 0;
        uint8_t ca = 0, ga = 0;
        if (!parse_theme_cmd(body + 2, &rgb, &ca, &ga)) {
            telemetry_store_record_rx_error();
            return;
        }
        telemetry_store_set_theme(rgb, ca, ga);
        if (s_cbs.on_theme_req != NULL) {
            s_cbs.on_theme_req();
        }
        return;
    }

    if (body[0] == 'N' && body[1] == ',') {
        char *f1 = body + 2;
        char *c1 = strchr(f1, ',');
        char *c2 = (c1 != NULL) ? strchr(c1 + 1, ',') : NULL;
        char *c3 = (c2 != NULL) ? strchr(c2 + 1, ',') : NULL;
        if (c1 == NULL || c2 == NULL || c3 == NULL || strchr(c3 + 1, ',') != NULL) {
            telemetry_store_record_rx_error();
            return;
        }
        *c1 = '\0';
        *c2 = '\0';
        *c3 = '\0';
        telemetry_store_set_nameplates(f1, c1 + 1, c2 + 1, c3 + 1);
        return;
    }

    if (body[0] == 'S' && body[1] == ',') {
        const char *sub = body + 2;
        if (strcmp(sub, "SLEEP") == 0) {
            if (s_cbs.on_sleep_req != NULL) {
                s_cbs.on_sleep_req(true);
            }
            return;
        }
        if (strcmp(sub, "WAKE") == 0) {
            if (s_cbs.on_sleep_req != NULL) {
                s_cbs.on_sleep_req(false);
            }
            return;
        }
        if (strncmp(sub, "ROT,", 4) == 0) {
            long r = 0;
            if (!parse_long_strict(sub + 4, &r) || (r != 0 && r != 1)) {
                telemetry_store_record_rx_error();
                return;
            }
            if (s_cbs.on_rot180_req != NULL) {
                s_cbs.on_rot180_req(r == 1);
            }
            return;
        }
        if (strncmp(sub, "LIGHT,", 6) == 0) {
            long lt = 0;
            if (!parse_long_strict(sub + 6, &lt) || (lt != 0 && lt != 1)) {
                telemetry_store_record_rx_error();
                return;
            }
            if (s_cbs.on_light_req != NULL) {
                s_cbs.on_light_req(lt == 1);
            }
            return;
        }
        if (strncmp(sub, "LOCK,", 5) == 0) {
            long lk = 0;
            if (!parse_long_strict(sub + 5, &lk) || (lk != 0 && lk != 1)) {
                telemetry_store_record_rx_error();
                return;
            }
            if (s_cbs.on_lock_req != NULL) {
                s_cbs.on_lock_req(lk == 1);
            }
            return;
        }
        telemetry_store_record_rx_error();
        return;
    }

    if (strncmp(body, "OTA_BEGIN,", 10) == 0) {
        char *p_size = body + 10;
        char *comma = strchr(p_size, ',');
        if (comma == NULL) {
            telemetry_store_record_rx_error();
            return;
        }
        *comma = '\0';
        long sz = 0;
        if (!parse_long_strict(p_size, &sz) || sz <= 0) {
            telemetry_store_record_rx_error();
            return;
        }
        if (s_cbs.on_ota_begin != NULL) {
            s_cbs.on_ota_begin((uint32_t)sz, comma + 1);
        }
        return;
    }

    ESP_LOGD(TAG, "忽略未知指令：%s", body);
}

void protocol_init(const protocol_callbacks_t *cbs)
{
    if (cbs != NULL) {
        s_cbs = *cbs;
    }
    s_pos = 0;
}

void protocol_feed_bytes(const uint8_t *data, size_t len)
{
    for (size_t i = 0; i < len; i++) {
        const char ch = (char)data[i];
        if (ch == '\r') {
            continue;
        }
        if (ch == '\n') {
            if (s_pos > 0) {
                s_line[s_pos] = '\0';
                handle_line(s_line);
                s_pos = 0;
            }
            continue;
        }
        if (ch == '$') {
            s_pos = 0;
        }
        if (s_pos < LINE_BUF_MAX - 1) {
            s_line[s_pos++] = ch;
        } else {
            s_pos = 0;
            telemetry_store_record_rx_error();
        }
    }
}
