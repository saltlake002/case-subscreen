// Monolith RGB888 display. Inclusive coordinates. No heap, RTOS or LVGL dependency.
#pragma once

#include <stdbool.h>
#include <stdint.h>

#define FRAME_RECT_LIMIT 64

typedef struct {
    int16_t x1, y1, x2, y2;
} frame_rect_t;

// Every scan buffer owns the damage accumulated since its last successful swap.
typedef struct {
    frame_rect_t rects[FRAME_RECT_LIMIT];
    uint8_t count;
    bool full;
} frame_damage_t;

// PPA rotates the pixels inside each block. Mirror its destination origin once.
static inline int32_t frame_origin(int32_t pos, int32_t length, int32_t extent, bool rotated)
{
    return rotated ? extent - pos - length : pos;
}

static inline uint32_t frame_pixels(frame_rect_t r)
{
    return (uint32_t)(r.x2 - r.x1 + 1) * (uint32_t)(r.y2 - r.y1 + 1);
}

static inline void frame_damage_reset(frame_damage_t *d, bool full)
{
    d->count = 0;
    d->full = full;
}

static inline void frame_damage_add(frame_damage_t *d, frame_rect_t r)
{
    if (d->full) return;
    // Coalesce adjacent strips and overlapping updates. Never increase the sum of
    // transferred pixels. Rescan after a union so a bridging strip merges both sides.
    for (unsigned i = 0; i < d->count;) {
        const frame_rect_t b = d->rects[i];
        if (r.x1 >= b.x1 && r.y1 >= b.y1 && r.x2 <= b.x2 && r.y2 <= b.y2) return;
        if (r.x1 <= b.x2 + 1 && b.x1 <= r.x2 + 1 && r.y1 <= b.y2 + 1 && b.y1 <= r.y2 + 1) {
            const frame_rect_t u = {
                r.x1 < b.x1 ? r.x1 : b.x1, r.y1 < b.y1 ? r.y1 : b.y1,
                r.x2 > b.x2 ? r.x2 : b.x2, r.y2 > b.y2 ? r.y2 : b.y2,
            };
            if (frame_pixels(u) <= frame_pixels(r) + frame_pixels(b)) {
                r = u;
                d->rects[i] = d->rects[--d->count];
                i = 0;
                continue;
            }
        }
        ++i;
    }
    if (d->count == FRAME_RECT_LIMIT) {
        frame_damage_reset(d, true);
    } else {
        d->rects[d->count++] = r;
    }
}

static inline bool frame_needs_full(const frame_damage_t *d, uint32_t screen_pixels)
{
    if (d->full) return true;
    uint32_t pixels = 0;
    for (unsigned i = 0; i < d->count; ++i) pixels += frame_pixels(d->rects[i]);
    return pixels >= screen_pixels;
}

// A page swipe reuses each scan buffer's stationary footer until LVGL changes it.
// Every new swipe, rotation or failed presentation resets the mask.
typedef struct { uint32_t dirty; } frame_footer_t;

static inline void frame_footer_invalidate(frame_footer_t *footer)
{
    footer->dirty = UINT32_MAX;
}

static inline bool frame_footer_pending(const frame_footer_t *footer, unsigned buffer)
{
    return (footer->dirty & (1U << buffer)) != 0;
}

static inline void frame_footer_commit(frame_footer_t *footer, unsigned buffer)
{
    footer->dirty &= ~(1U << buffer);
}
