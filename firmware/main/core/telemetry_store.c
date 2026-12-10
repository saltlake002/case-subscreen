// -*- coding: utf-8 -*-
#include "telemetry_store.h"

#include <math.h>
#include <string.h>

#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/portmacro.h"

#define LIVE_TIMEOUT_MS         5000U
#define HISTORY_INTERVAL_US     1000000LL  // 每 1 秒推入 1 个曲线采样点（60 点 = 60 秒窗口）

static portMUX_TYPE s_lock = portMUX_INITIALIZER_UNLOCKED;
static telemetry_snapshot_t s_snap = {0};
static int64_t s_last_live_us = 0;
static int64_t s_last_hist_us = 0;
static bool s_has_ever_received_live = false;
static bool s_smooth_seeded = false;
static float s_demo_phase = 0.0f;

static inline float clampf(float v, float lo, float hi)
{
    return v < lo ? lo : (v > hi ? hi : v);
}

static inline float lerp_exp(float curr, float target, float alpha)
{
    const float diff = target - curr;
    if (fabsf(diff) < 0.05f) {
        return target;
    }
    return curr + diff * alpha;
}

static void push_history_point(const telemetry_metrics_t *m)
{
    memmove(&s_snap.hist_cpu_usage[0], &s_snap.hist_cpu_usage[1],
            (TELEMETRY_HISTORY_LEN - 1) * sizeof(int16_t));
    memmove(&s_snap.hist_gpu_usage[0], &s_snap.hist_gpu_usage[1],
            (TELEMETRY_HISTORY_LEN - 1) * sizeof(int16_t));
    memmove(&s_snap.hist_cpu_temp[0], &s_snap.hist_cpu_temp[1],
            (TELEMETRY_HISTORY_LEN - 1) * sizeof(int16_t));
    memmove(&s_snap.hist_gpu_temp[0], &s_snap.hist_gpu_temp[1],
            (TELEMETRY_HISTORY_LEN - 1) * sizeof(int16_t));

    s_snap.hist_cpu_usage[TELEMETRY_HISTORY_LEN - 1] = (int16_t)lroundf(clampf(m->cpu_usage, 0.0f, 100.0f));
    s_snap.hist_gpu_usage[TELEMETRY_HISTORY_LEN - 1] = (int16_t)lroundf(clampf(m->gpu_usage, 0.0f, 100.0f));
    s_snap.hist_cpu_temp[TELEMETRY_HISTORY_LEN - 1] = (int16_t)lroundf(clampf(m->cpu_temp, 0.0f, 110.0f));
    s_snap.hist_gpu_temp[TELEMETRY_HISTORY_LEN - 1] = (int16_t)lroundf(clampf(m->gpu_temp, 0.0f, 110.0f));
    s_snap.hist_version++;
}

static void generate_demo_metrics(float t, telemetry_metrics_t *out)
{
    // 自然的轻游戏负载波动模型，便于脱机直观检验排版、插值与曲线动效
    const float w1 = sinf(t * 0.42f);
    const float w2 = sinf(t * 1.15f + 0.9f);
    const float w3 = cosf(t * 0.27f);

    out->cpu_usage = clampf(38.0f + 16.0f * w1 + 6.0f * w2, 8.0f, 96.0f);
    out->cpu_temp = clampf(54.0f + 8.5f * w1 + 2.0f * w3, 36.0f, 88.0f);
    out->cpu_clock_mhz = clampf(4850.0f + 350.0f * w1 + 120.0f * w2, 3200.0f, 5500.0f);
    out->cpu_power_w = clampf(48.0f + 22.0f * w1 + 7.0f * w2, 18.0f, 125.0f);

    out->gpu_usage = clampf(72.0f + 15.0f * w3 + 5.0f * w2, 15.0f, 99.0f);
    out->gpu_temp = clampf(63.0f + 7.0f * w3 + 1.8f * w1, 40.0f, 85.0f);
    out->gpu_clock_mhz = clampf(2560.0f + 160.0f * w3 + 50.0f * w2, 1800.0f, 2850.0f);
    out->gpu_power_w = clampf(195.0f + 45.0f * w3 + 12.0f * w2, 45.0f, 320.0f);
    out->vram_total_gb = 16.0f;
    out->vram_used_gb = clampf(9.2f + 0.9f * w3, 2.0f, 15.5f);

    out->ram_total_gb = 32.0f;
    out->ram_used_gb = clampf(15.4f + 0.8f * w1, 6.0f, 30.0f);

    out->fps = clampf(142.0f + 18.0f * w2 - 8.0f * w1, 60.0f, 240.0f);
    out->fps_1p_low = clampf(out->fps * 0.78f + 4.0f * w3, 40.0f, out->fps);
}

void telemetry_store_init(void)
{
    portENTER_CRITICAL(&s_lock);
    memset(&s_snap, 0, sizeof(s_snap));
    s_snap.mode = TELEMETRY_MODE_DEMO;
    s_snap.demo_forced = false;
    s_last_live_us = 0;
    s_last_hist_us = esp_timer_get_time();
    s_has_ever_received_live = false;
    s_smooth_seeded = false;
    s_demo_phase = 0.0f;

    // 预填充 60 秒柔和初始历史，避免开机曲线一片空白
    for (int i = 0; i < TELEMETRY_HISTORY_LEN; i++) {
        telemetry_metrics_t m = {0};
        generate_demo_metrics((float)i * 0.25f, &m);
        s_snap.hist_cpu_usage[i] = (int16_t)lroundf(m.cpu_usage);
        s_snap.hist_gpu_usage[i] = (int16_t)lroundf(m.gpu_usage);
        s_snap.hist_cpu_temp[i] = (int16_t)lroundf(m.cpu_temp);
        s_snap.hist_gpu_temp[i] = (int16_t)lroundf(m.gpu_temp);
    }
    s_snap.hist_version = 1;
    portEXIT_CRITICAL(&s_lock);
}

void telemetry_store_push_live(const telemetry_metrics_t *metrics)
{
    if (metrics == NULL) {
        return;
    }
    const int64_t now = esp_timer_get_time();
    portENTER_CRITICAL(&s_lock);
    const bool first_live = !s_has_ever_received_live;
    s_has_ever_received_live = true;
    s_last_live_us = now;
    s_snap.rx_packets++;
    if (!s_snap.demo_forced) {
        s_snap.mode = TELEMETRY_MODE_LIVE;
        s_snap.raw = *metrics;
        if (first_live) {
            // 首次切入真实数据时清空演示历史，快速贴合真实值
            s_snap.smooth = *metrics;
            s_smooth_seeded = true;
            for (int i = 0; i < TELEMETRY_HISTORY_LEN; i++) {
                s_snap.hist_cpu_usage[i] = (int16_t)lroundf(clampf(metrics->cpu_usage, 0.0f, 100.0f));
                s_snap.hist_gpu_usage[i] = (int16_t)lroundf(clampf(metrics->gpu_usage, 0.0f, 100.0f));
                s_snap.hist_cpu_temp[i] = (int16_t)lroundf(clampf(metrics->cpu_temp, 0.0f, 110.0f));
                s_snap.hist_gpu_temp[i] = (int16_t)lroundf(clampf(metrics->gpu_temp, 0.0f, 110.0f));
            }
            s_snap.hist_version++;
        }
    }
    portEXIT_CRITICAL(&s_lock);
}

void telemetry_store_record_rx_error(void)
{
    portENTER_CRITICAL(&s_lock);
    s_snap.rx_errors++;
    portEXIT_CRITICAL(&s_lock);
}

void telemetry_store_set_demo_forced(bool enable)
{
    portENTER_CRITICAL(&s_lock);
    s_snap.demo_forced = enable;
    if (enable) {
        s_snap.mode = TELEMETRY_MODE_DEMO;
    }
    portEXIT_CRITICAL(&s_lock);
}

void telemetry_store_tick(float dt_sec)
{
    if (dt_sec <= 0.0f || dt_sec > 0.5f) {
        dt_sec = 0.033f;
    }
    const int64_t now = esp_timer_get_time();
    // 指数平滑系数：时间常数 ~0.16s，30Hz 下 alpha ≈ 0.19，数据从 1Hz 采样丝滑过渡
    const float alpha = 1.0f - expf(-dt_sec / 0.16f);

    portENTER_CRITICAL(&s_lock);
    s_demo_phase += dt_sec;

    if (s_snap.demo_forced || !s_has_ever_received_live) {
        s_snap.mode = TELEMETRY_MODE_DEMO;
        s_snap.age_ms = 0;
        generate_demo_metrics(s_demo_phase, &s_snap.raw);
    } else {
        const uint32_t age_ms = (uint32_t)((now - s_last_live_us) / 1000LL);
        s_snap.age_ms = age_ms;
        s_snap.mode = (age_ms > LIVE_TIMEOUT_MS) ? TELEMETRY_MODE_OFFLINE : TELEMETRY_MODE_LIVE;
    }

    if (!s_smooth_seeded) {
        s_snap.smooth = s_snap.raw;
        s_smooth_seeded = true;
    } else {
        const telemetry_metrics_t *t = &s_snap.raw;
        telemetry_metrics_t *s = &s_snap.smooth;
        s->cpu_usage     = lerp_exp(s->cpu_usage, t->cpu_usage, alpha);
        s->cpu_temp      = lerp_exp(s->cpu_temp, t->cpu_temp, alpha);
        s->cpu_clock_mhz = lerp_exp(s->cpu_clock_mhz, t->cpu_clock_mhz, alpha);
        s->cpu_power_w   = lerp_exp(s->cpu_power_w, t->cpu_power_w, alpha);

        s->gpu_usage     = lerp_exp(s->gpu_usage, t->gpu_usage, alpha);
        s->gpu_temp      = lerp_exp(s->gpu_temp, t->gpu_temp, alpha);
        s->gpu_clock_mhz = lerp_exp(s->gpu_clock_mhz, t->gpu_clock_mhz, alpha);
        s->gpu_power_w   = lerp_exp(s->gpu_power_w, t->gpu_power_w, alpha);
        s->vram_used_gb  = lerp_exp(s->vram_used_gb, t->vram_used_gb, alpha);
        s->vram_total_gb = t->vram_total_gb;

        s->ram_used_gb   = lerp_exp(s->ram_used_gb, t->ram_used_gb, alpha);
        s->ram_total_gb  = t->ram_total_gb;

        s->fps           = (t->fps <= 0.0f) ? 0.0f : lerp_exp(s->fps <= 0.0f ? t->fps : s->fps, t->fps, alpha);
        s->fps_1p_low    = (t->fps_1p_low <= 0.0f) ? 0.0f
                           : lerp_exp(s->fps_1p_low <= 0.0f ? t->fps_1p_low : s->fps_1p_low, t->fps_1p_low, alpha);
    }

    if (now - s_last_hist_us >= HISTORY_INTERVAL_US) {
        s_last_hist_us = now;
        if (s_snap.mode != TELEMETRY_MODE_OFFLINE) {
            push_history_point(&s_snap.raw);
        }
    }
    portEXIT_CRITICAL(&s_lock);
}

void telemetry_store_get_snapshot(telemetry_snapshot_t *out_snap)
{
    if (out_snap == NULL) {
        return;
    }
    portENTER_CRITICAL(&s_lock);
    *out_snap = s_snap;
    portEXIT_CRITICAL(&s_lock);
}
