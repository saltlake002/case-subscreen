// -*- coding: utf-8 -*-
#include "pad_store.h"
#include "esp_timer.h"

static int64_t s_mic_at;

#include <string.h>

#include "freertos/FreeRTOS.h"
#include "freertos/portmacro.h"

static portMUX_TYPE s_lock = portMUX_INITIALIZER_UNLOCKED;
static pad_status_t s_st = {0};

static const char *s_def_titles[PAD_SLOT_COUNT] = {
    "AUDIO OUT", "MIC MUTE",
    "SNIP SHOT", "DESKTOP",
    "TASK MGR",  "GAME BAR",
    "PWR PLAN",  "THEME",
    "LOCK PC",   "SLEEP LCD",
};

static const char *s_def_subs[PAD_SLOT_COUNT] = {
    "DEFAULT",      "LIVE",
    "WIN+SHF+S",    "WIN+D",
    "CTRL+SHF+ESC", "WIN+G",
    "BALANCED",     "PURE BLACK",
    "LOCK WIN",     "TAP TO WAKE",
};

static void copy_label(char *dst, size_t dst_sz, const char *src, const char *fallback)
{
    if (dst_sz == 0) return;
    const char *use = (src != NULL && src[0] != '\0') ? src : fallback;
    if (use == NULL) {
        dst[0] = '\0';
        return;
    }
    size_t n = strlen(use);
    if (n >= dst_sz) n = dst_sz - 1;
    memcpy(dst, use, n);
    dst[n] = '\0';
}

void pad_store_init(void)
{
    portENTER_CRITICAL(&s_lock);
    memset(&s_st, 0, sizeof(s_st));
    copy_label(s_st.audio_out, sizeof(s_st.audio_out), NULL, "DEFAULT");
    for (uint8_t i = 0; i < PAD_SLOT_COUNT; i++) {
        copy_label(s_st.slots[i].title, sizeof(s_st.slots[i].title), s_def_titles[i], "KEY");
        copy_label(s_st.slots[i].sub, sizeof(s_st.slots[i].sub), s_def_subs[i], "");
        s_st.slots[i].custom = false;
    }
    s_st.version = 1;
    portEXIT_CRITICAL(&s_lock);
}

void pad_store_push_status(bool mic_known, bool mic_muted, bool high_perf, const char *audio_out)
{
    portENTER_CRITICAL(&s_lock);
    s_mic_at = esp_timer_get_time();
    s_st.mic_known = mic_known;
    s_st.mic_muted = mic_known && mic_muted;
    s_st.high_perf = high_perf;
    copy_label(s_st.audio_out, sizeof(s_st.audio_out), audio_out, "DEFAULT");
    s_st.version++;
    portEXIT_CRITICAL(&s_lock);
}

void pad_store_set_slot_label(uint8_t slot, const char *title, const char *sub, bool custom)
{
    if (slot >= PAD_SLOT_COUNT) return;
    portENTER_CRITICAL(&s_lock);
    copy_label(s_st.slots[slot].title, sizeof(s_st.slots[slot].title), title, s_def_titles[slot]);
    copy_label(s_st.slots[slot].sub, sizeof(s_st.slots[slot].sub), sub, s_def_subs[slot]);
    s_st.slots[slot].custom = custom;
    s_st.version++;
    portEXIT_CRITICAL(&s_lock);
}

void pad_store_invalidate_mic(void)
{
    portENTER_CRITICAL(&s_lock);
    s_st.mic_known = s_st.mic_muted = false;
    s_st.version++;
    portEXIT_CRITICAL(&s_lock);
}

void pad_store_toggle_local_power(void)
{
    portENTER_CRITICAL(&s_lock);
    s_st.high_perf = !s_st.high_perf;
    s_st.version++;
    portEXIT_CRITICAL(&s_lock);
}

void pad_store_get(pad_status_t *out)
{
    if (out == NULL) return;
    portENTER_CRITICAL(&s_lock);
    if (s_st.mic_known && esp_timer_get_time() - s_mic_at > 7000000LL) {
        s_st.mic_known = s_st.mic_muted = false;
        s_st.version++;
    }
    *out = s_st;
    portEXIT_CRITICAL(&s_lock);
}
