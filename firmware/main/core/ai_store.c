// -*- coding: utf-8 -*-
#include "ai_store.h"
#include "esp_timer.h"

#include <stdio.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/portmacro.h"

static portMUX_TYPE s_lock = portMUX_INITIALIZER_UNLOCKED;
static ai_snapshot_t s_ai = {0};
static int64_t s_beacon_us, s_history_us;
static int64_t s_quota_us[AI_QUOTA_SLOTS], s_usage_us[AI_PERIOD_COUNT], s_model_us[AI_MODEL_SLOTS];
#define AI_BEACON_TTL_US 15000000LL
#define AI_DATA_TTL_US 130000000LL  // two missed full snapshots plus jitter

static void copy_str(char *dst, size_t dst_sz, const char *src)
{
    if (dst_sz == 0) return;
    if (src == NULL) {
        dst[0] = '\0';
        return;
    }
    (void)snprintf(dst, dst_sz, "%s", src);
}

void ai_store_init(void)
{
    portENTER_CRITICAL(&s_lock);
    memset(&s_ai, 0, sizeof(s_ai));
    s_beacon_us = s_history_us = 0;
    memset(s_quota_us, 0, sizeof s_quota_us);
    memset(s_usage_us, 0, sizeof s_usage_us);
    memset(s_model_us, 0, sizeof s_model_us);
    s_ai.has_live = false;
    s_ai.version = 1;
    s_ai.beacon_state = AI_STATE_STANDBY;
    copy_str(s_ai.agy_model, sizeof(s_ai.agy_model), "--");
    copy_str(s_ai.codex_model, sizeof(s_ai.codex_model), "--");
    copy_str(s_ai.headline, sizeof(s_ai.headline), "WAITING FOR AGENT");

    // 默认占位标签，未连 USB 时也有完整工业感预览骨架
    const char *def_labels[AI_QUOTA_SLOTS] = {
        "SESSION 5H", "WEEKLY 7D",
        "GEMINI 5H", "GEMINI 7D",
        "CLAUDE/GPT 5H", "CLAUDE/GPT 7D",
    };
    const uint8_t def_provs[AI_QUOTA_SLOTS] = {
        AI_PROV_CODEX, AI_PROV_CODEX,
        AI_PROV_ANTIGRAVITY, AI_PROV_ANTIGRAVITY,
        AI_PROV_ANTIGRAVITY, AI_PROV_ANTIGRAVITY,
    };
    for (uint8_t i = 0; i < AI_QUOTA_SLOTS; i++) {
        s_ai.quotas[i].provider = def_provs[i];
        s_ai.quotas[i].rem_pct = -1;
        s_ai.quotas[i].pace_pct = -1;
        copy_str(s_ai.quotas[i].reset_str, sizeof(s_ai.quotas[i].reset_str), "--");
        copy_str(s_ai.quotas[i].label, sizeof(s_ai.quotas[i].label), def_labels[i]);
    }
    copy_str(s_ai.months[0], sizeof(s_ai.months[0]), "SEP");
    copy_str(s_ai.months[1], sizeof(s_ai.months[1]), "OCT");
    copy_str(s_ai.months[2], sizeof(s_ai.months[2]), "NOV");
    copy_str(s_ai.months[3], sizeof(s_ai.months[3]), "DEC");
    portEXIT_CRITICAL(&s_lock);
}

void ai_store_push_beacon(uint8_t state, uint8_t active_cnt, uint32_t run_sec,
                          uint8_t agy_state, uint32_t agy_age_s,
                          uint8_t codex_state, uint32_t codex_age_s,
                          uint64_t today_tok_k, uint32_t today_cost_cents,
                          const char *agy_model, const char *codex_model, const char *headline)
{
    portENTER_CRITICAL(&s_lock);
    s_beacon_us = esp_timer_get_time();
    s_ai.has_live = true;
    const uint8_t prev_state = s_ai.beacon_state;
    s_ai.beacon_state = (state <= AI_STATE_ATTN) ? state : AI_STATE_STANDBY;
    s_ai.active_cnt = active_cnt;
    s_ai.run_sec = run_sec;
    s_ai.agy_state = (agy_state <= AI_STATE_ATTN) ? agy_state : AI_STATE_STANDBY;
    s_ai.agy_age_s = agy_age_s;
    s_ai.codex_state = (codex_state <= AI_STATE_ATTN) ? codex_state : AI_STATE_STANDBY;
    s_ai.codex_age_s = codex_age_s;
    s_ai.today_tok_k = today_tok_k;
    s_ai.today_cost_cents = today_cost_cents;
    if (agy_model && agy_model[0]) copy_str(s_ai.agy_model, sizeof(s_ai.agy_model), agy_model);
    if (codex_model && codex_model[0]) copy_str(s_ai.codex_model, sizeof(s_ai.codex_model), codex_model);
    if (headline) copy_str(s_ai.headline, sizeof(s_ai.headline), headline);
    // 状态跃迁到新的 READY/ATTN 或重新进入 WORKING 时自动解除旧消警标记
    if (s_ai.beacon_state != prev_state &&
        (s_ai.beacon_state == AI_STATE_WORKING || s_ai.beacon_state == AI_STATE_READY ||
         s_ai.beacon_state == AI_STATE_ATTN)) {
        s_ai.acked = false;
        s_ai.beacon_seq++;
    }
    s_ai.version++;
    portEXIT_CRITICAL(&s_lock);
}

void ai_store_push_quota(uint8_t slot, uint8_t provider, int8_t rem_pct, int8_t pace_pct,
                         const char *reset_str, const char *label)
{
    if (slot >= AI_QUOTA_SLOTS) return;
    portENTER_CRITICAL(&s_lock);
    s_quota_us[slot] = esp_timer_get_time();
    ai_quota_slot_t *q = &s_ai.quotas[slot];
    q->provider = provider;
    q->rem_pct = (rem_pct < 0) ? -1 : ((rem_pct > 100) ? 100 : rem_pct);
    q->pace_pct = (pace_pct < 0) ? -1 : ((pace_pct > 100) ? 100 : pace_pct);
    copy_str(q->reset_str, sizeof(q->reset_str), reset_str ? reset_str : "--");
    if (label && label[0]) {
        copy_str(q->label, sizeof(q->label), label);
    }
    s_ai.version++;
    portEXIT_CRITICAL(&s_lock);
}

void ai_store_push_usage(uint8_t period, uint64_t total_k, uint64_t agy_k, uint64_t codex_k,
                         uint64_t input_k, uint64_t cache_k, uint64_t output_k,
                         uint32_t sessions, uint32_t cost_cents, uint32_t saved_cents)
{
    if (period >= AI_PERIOD_COUNT) return;
    portENTER_CRITICAL(&s_lock);
    s_usage_us[period] = esp_timer_get_time();
    s_ai.usage_mask |= 1U << period;
    ai_usage_period_t *p = &s_ai.periods[period];
    p->total_k = total_k;
    p->agy_k = agy_k;
    p->codex_k = codex_k;
    p->input_k = input_k;
    p->cache_k = cache_k;
    p->output_k = output_k;
    p->sessions = sessions;
    p->cost_cents = cost_cents;
    p->saved_cents = saved_cents;
    s_ai.version++;
    portEXIT_CRITICAL(&s_lock);
}

void ai_store_push_model(uint8_t idx, uint8_t provider, uint64_t tok_k, uint32_t cost_cents,
                         uint8_t pct, const char *name)
{
    if (idx >= AI_MODEL_SLOTS) return;
    portENTER_CRITICAL(&s_lock);
    s_model_us[idx] = esp_timer_get_time();
    ai_model_entry_t *m = &s_ai.models[idx];
    m->provider = provider;
    m->tok_k = tok_k;
    m->cost_cents = cost_cents;
    m->pct = (pct > 100) ? 100 : pct;
    copy_str(m->name, sizeof(m->name), name ? name : "--");
    s_ai.version++;
    portEXIT_CRITICAL(&s_lock);
}

void ai_store_push_hist(const uint8_t agy_curve[AI_CURVE_DAYS],
                        const uint8_t codex_curve[AI_CURVE_DAYS],
                        const uint8_t heat[AI_HEAT_DAYS],
                        const char *m0, const char *m1, const char *m2, const char *m3)
{
    portENTER_CRITICAL(&s_lock);
    s_history_us = esp_timer_get_time();
    if (agy_curve) memcpy(s_ai.curve_agy, agy_curve, AI_CURVE_DAYS);
    if (codex_curve) memcpy(s_ai.curve_codex, codex_curve, AI_CURVE_DAYS);
    if (heat) memcpy(s_ai.heat, heat, AI_HEAT_DAYS);
    if (m0 && m0[0]) copy_str(s_ai.months[0], sizeof(s_ai.months[0]), m0);
    if (m1 && m1[0]) copy_str(s_ai.months[1], sizeof(s_ai.months[1]), m1);
    if (m2 && m2[0]) copy_str(s_ai.months[2], sizeof(s_ai.months[2]), m2);
    if (m3 && m3[0]) copy_str(s_ai.months[3], sizeof(s_ai.months[3]), m3);
    s_ai.version++;
    portEXIT_CRITICAL(&s_lock);
}

static void clear_period(uint8_t period)
{
    s_ai.usage_mask &= ~(1U << period);
    s_usage_us[period] = 0;
    memset(&s_ai.periods[period], 0, sizeof s_ai.periods[period]);
    s_ai.version++;
}

void ai_store_clear_usage(uint8_t period)
{
    if (period >= AI_PERIOD_COUNT) return;
    portENTER_CRITICAL(&s_lock);
    clear_period(period);
    portEXIT_CRITICAL(&s_lock);
}

void ai_store_expire(int64_t now_us)
{
    portENTER_CRITICAL(&s_lock);
    if (s_ai.has_live && now_us - s_beacon_us >= AI_BEACON_TTL_US) {
        s_ai.has_live = false;
        s_ai.acked = false;
        s_ai.active_cnt = s_ai.run_sec = 0;
        s_ai.beacon_state = s_ai.agy_state = s_ai.codex_state = AI_STATE_STANDBY;
        s_ai.agy_age_s = s_ai.codex_age_s = 604800;
        copy_str(s_ai.headline, sizeof s_ai.headline, "WAITING FOR AGENT");
        copy_str(s_ai.agy_model, sizeof s_ai.agy_model, "--");
        copy_str(s_ai.codex_model, sizeof s_ai.codex_model, "--");
        s_ai.version++;
    }
    for (unsigned i = 0; i < AI_QUOTA_SLOTS; ++i) {
        if (s_quota_us[i] && now_us - s_quota_us[i] >= AI_DATA_TTL_US) {
            s_quota_us[i] = 0;
            s_ai.quotas[i].rem_pct = s_ai.quotas[i].pace_pct = -1;
            copy_str(s_ai.quotas[i].reset_str, sizeof s_ai.quotas[i].reset_str, "--");
            s_ai.version++;
        }
    }
    for (unsigned i = 0; i < AI_PERIOD_COUNT; ++i) {
        if (s_usage_us[i] && now_us - s_usage_us[i] >= AI_DATA_TTL_US) clear_period(i);
    }
    for (unsigned i = 0; i < AI_MODEL_SLOTS; ++i) {
        if (s_model_us[i] && now_us - s_model_us[i] >= AI_DATA_TTL_US) {
            s_model_us[i] = 0;
            memset(&s_ai.models[i], 0, sizeof s_ai.models[i]);
            s_ai.version++;
        }
    }
    if (s_history_us && now_us - s_history_us >= AI_DATA_TTL_US) {
        s_history_us = 0;
        memset(s_ai.curve_agy, 0, sizeof s_ai.curve_agy);
        memset(s_ai.curve_codex, 0, sizeof s_ai.curve_codex);
        memset(s_ai.heat, 0, sizeof s_ai.heat);
        s_ai.version++;
    }
    portEXIT_CRITICAL(&s_lock);
}

void ai_store_ack_local(void)
{
    portENTER_CRITICAL(&s_lock);
    s_ai.acked = true;
    if (s_ai.beacon_state == AI_STATE_READY || s_ai.beacon_state == AI_STATE_ATTN) {
        s_ai.beacon_state = AI_STATE_STANDBY;
    }
    s_ai.version++;
    portEXIT_CRITICAL(&s_lock);
}

void ai_store_get_snapshot(ai_snapshot_t *out)
{
    if (out == NULL) return;
    portENTER_CRITICAL(&s_lock);
    *out = s_ai;
    portEXIT_CRITICAL(&s_lock);
}

bool ai_store_has_attention(void)
{
    bool attn = false;
    portENTER_CRITICAL(&s_lock);
    if (s_ai.has_live && !s_ai.acked &&
        (s_ai.beacon_state == AI_STATE_READY || s_ai.beacon_state == AI_STATE_ATTN)) {
        attn = true;
    }
    portEXIT_CRITICAL(&s_lock);
    return attn;
}
