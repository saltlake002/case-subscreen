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
//   4. 设备握手探测：
//      $PING\n   -> 回复: $PONG,case-subscreen,440x1920,v1.0\n

#include "protocol.h"
#include "core/telemetry_store.h"

#include <ctype.h>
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
        out[i] = strtof(p, &end);
        if (end == p) {
            return false;
        }
        if (i < count - 1) {
            if (*end != ',') {
                return false;
            }
            p = end + 1;
        }
    }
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
            static const char pong[] = "$PONG,case-subscreen,440x1920,v1.0\n";
            s_cbs.on_reply(pong, sizeof(pong) - 1);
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
        return;
    }

    if (body[0] == 'B' && body[1] == ',') {
        const long pct = strtol(body + 2, NULL, 10);
        if (pct >= 0 && pct <= 100 && s_cbs.on_brightness_req != NULL) {
            s_cbs.on_brightness_req((uint8_t)pct);
        }
        return;
    }

    if (body[0] == 'P' && body[1] == ',') {
        const long page = strtol(body + 2, NULL, 10);
        if (page >= 0 && page <= 4 && s_cbs.on_page_req != NULL) {
            s_cbs.on_page_req((uint8_t)page);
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
