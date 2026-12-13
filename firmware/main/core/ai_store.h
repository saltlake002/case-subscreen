// -*- coding: utf-8 -*-
// Monolith OS — AI 状态灯塔（04 AI）与 额度/Token 算力账本（05 TKN）线程安全数据仓库
#pragma once

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define AI_STATE_STANDBY 0U
#define AI_STATE_WORKING 1U
#define AI_STATE_READY   2U
#define AI_STATE_ATTN    3U

#define AI_PROV_CODEX       0U
#define AI_PROV_ANTIGRAVITY 1U

#define AI_QUOTA_SLOTS   6U // 0..1=Codex(5H/7D), 2..5=Antigravity(Gem5H/7D, 3P5H/7D)
#define AI_PERIOD_COUNT  3U // 0=90D, 1=7D, 2=TODAY
#define AI_MODEL_SLOTS   3U
#define AI_CURVE_DAYS    30U
#define AI_HEAT_WEEKS    14U
#define AI_HEAT_DAYS     (AI_HEAT_WEEKS * 7U) // 98 天圆点热力图

typedef struct {
    uint8_t  provider;   // AI_PROV_CODEX / AI_PROV_ANTIGRAVITY
    int8_t   rem_pct;    // 0..100, -1=不可用
    int8_t   pace_pct;   // 0..100 (剩余时间占比, 用于白线标尺), -1=无倒计时
    char     reset_str[12];
    char     label[20];
} ai_quota_slot_t;

typedef struct {
    uint64_t total_k;    // Token 总量（千为单位，支持万亿级）
    uint64_t agy_k;
    uint64_t codex_k;
    uint64_t input_k;
    uint64_t cache_k;
    uint64_t output_k;
    uint32_t sessions;
    uint32_t cost_cents;
    uint32_t saved_cents;
} ai_usage_period_t;

typedef struct {
    uint8_t  provider;
    uint64_t tok_k;
    uint32_t cost_cents;
    uint8_t  pct;
    char     name[24];
} ai_model_entry_t;

typedef struct {
    bool     has_live;
    uint8_t  usage_mask; // bit 0 = 90 days, bit 1 = week, bit 2 = today
    uint32_t version;

    // 04 AI 灯塔实时状态
    uint8_t  beacon_state;    // 0=STANDBY, 1=WORKING, 2=READY, 3=ATTN
    uint8_t  active_cnt;
    uint32_t run_sec;
    uint8_t  agy_state;
    uint32_t agy_age_s;
    uint8_t  codex_state;
    uint32_t codex_age_s;
    uint64_t today_tok_k;
    uint32_t today_cost_cents;
    char     agy_model[24];
    char     codex_model[24];
    char     headline[32];

    // 05 TKN 额度与账本
    ai_quota_slot_t   quotas[AI_QUOTA_SLOTS];
    ai_usage_period_t periods[AI_PERIOD_COUNT];
    ai_model_entry_t  models[AI_MODEL_SLOTS];
    uint8_t           curve_agy[AI_CURVE_DAYS];   // 0..35
    uint8_t           curve_codex[AI_CURVE_DAYS]; // 0..35
    uint8_t           heat[AI_HEAT_DAYS];         // 0..4
    char              months[4][4];               // 4 个月份刻度（如 SEP/OCT/NOV/DEC）

    // 本地消警标记：用户点 ACK 或 FOCUS T3 后临时压制 READY/ATTN 顶带闪烁，直至下次新事件
    bool     acked;
    uint32_t beacon_seq;
} ai_snapshot_t;

void ai_store_init(void);
void ai_store_push_beacon(uint8_t state, uint8_t active_cnt, uint32_t run_sec,
                          uint8_t agy_state, uint32_t agy_age_s,
                          uint8_t codex_state, uint32_t codex_age_s,
                          uint64_t today_tok_k, uint32_t today_cost_cents,
                          const char *agy_model, const char *codex_model, const char *headline);
void ai_store_push_quota(uint8_t slot, uint8_t provider, int8_t rem_pct, int8_t pace_pct,
                         const char *reset_str, const char *label);
void ai_store_push_usage(uint8_t period, uint64_t total_k, uint64_t agy_k, uint64_t codex_k,
                         uint64_t input_k, uint64_t cache_k, uint64_t output_k,
                         uint32_t sessions, uint32_t cost_cents, uint32_t saved_cents);
void ai_store_push_model(uint8_t idx, uint8_t provider, uint64_t tok_k, uint32_t cost_cents,
                         uint8_t pct, const char *name);
void ai_store_push_hist(const uint8_t agy_curve[AI_CURVE_DAYS],
                        const uint8_t codex_curve[AI_CURVE_DAYS],
                        const uint8_t heat[AI_HEAT_DAYS],
                        const char *m0, const char *m1, const char *m2, const char *m3);
void ai_store_clear_usage(uint8_t period);
void ai_store_expire(int64_t now_us);
void ai_store_ack_local(void);
void ai_store_get_snapshot(ai_snapshot_t *out);
bool ai_store_has_attention(void);

#ifdef __cplusplus
}
#endif
