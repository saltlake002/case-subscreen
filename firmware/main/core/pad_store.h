// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define PAD_SLOT_COUNT 10U

typedef struct {
    char title[16];
    char sub[18];
    bool custom;
} pad_slot_label_t;

typedef struct {
    bool mic_known;
    bool mic_muted;
    bool high_perf;
    char audio_out[24];
    pad_slot_label_t slots[PAD_SLOT_COUNT];
    uint32_t version;
} pad_status_t;

void pad_store_init(void);
void pad_store_push_status(bool mic_known, bool mic_muted, bool high_perf, const char *audio_out);
void pad_store_set_slot_label(uint8_t slot, const char *title, const char *sub, bool custom);
void pad_store_invalidate_mic(void);
void pad_store_toggle_local_power(void);
void pad_store_get(pad_status_t *out);

#ifdef __cplusplus
}
#endif
