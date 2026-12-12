// -*- coding: utf-8 -*-
// 极简低耦合监控协议解析器（不依赖任何 JSON/Protobuf 库，零堆分配）
//
// 协议格式（UTF-8 ASCII 行，以 \n 结束，*XX 为 '$' 之后到 '*' 之前字节的 8 位 XOR 十六进制校验）：
//   1. 硬件监控帧：
//      $M,cpu_u,cpu_t,cpu_f,cpu_p,gpu_u,gpu_t,gpu_f,gpu_p,vram_u,vram_t,ram_u,ram_t,fps,fps1*XX\n
//   2. 远程调光：
//      $B,60*XX\n
//   3. 远程切页（0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS, 4=CONTROL）：
//      $P,1*XX\n
//   4. 主题信号色与温控红警阈值同步（6 位 RGB 十六进制 + CPU/GPU 阈值 60..100）：
//      $C,E52521,82,82*XX\n
//   5. 硬件铭牌同步：
//      $N,9850X3D,RYZEN 7 9850X3D,RX 7800 XT,RADEON RX 7800 XT*XX\n
//   6. 电源、方向与明暗主题控制：
//      $S,SLEEP*XX\n  /  $S,WAKE*XX\n  /  $S,ROT,0|1*XX\n  /  $S,LIGHT,0|1*XX\n
//   7. 免拔线 USB 高速 OTA：
//      $OTA_BEGIN,<size_bytes>,<sha256_64hex>*XX\n
//   8. 设备握手探测：
//      $PING\n   -> 回复: $PONG,case-subscreen,440x1920,v3.0,<ota_slot>\n

#include "protocol.h"
#include "usb_ota.h"
#include "core/telemetry_store.h"

#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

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

static bool verify_and_strip_checksum(char *payload)
{
    char *star = strrchr(payload, '*');
    if (star == NULL) {
        // 允许无校验的调试命令（如 $PING）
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
        if (s_cbs.on_reply != NULL) {
            char pong[72];
            const int n = snprintf(pong, sizeof(pong),
                                   "$PONG,case-subscreen,440x1920,v3.0,%s\n",
                                   usb_ota_running_partition_label());
            if (n > 0) {
                s_cbs.on_reply(pong, (size_t)n);
            }
        }
        return;
    }

    if (body[0] == 'M' && body[1] == ',') {
        float v[14] = {0};
        if (!parse_float_fields(body + 2, v, 14)) {
            telemetry_store_record_rx_error();
            return;
        }
        const telemetry_metrics_t m = {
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
        long page = 0;
        if (!parse_long_strict(body + 2, &page) || page < 0 || page > 4) {
            telemetry_store_record_rx_error();
            return;
        }
        if (s_cbs.on_page_req != NULL) {
            s_cbs.on_page_req((uint8_t)page);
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
            // 新帧起始自动对齐，避免残留脏字节污染后续帧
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
