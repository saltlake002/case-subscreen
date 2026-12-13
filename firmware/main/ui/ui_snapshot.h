#pragma once

#include "lvgl.h"

// Render one band of an opaque page in page coordinates, on the LVGL thread.
bool ui_snapshot_band(lv_obj_t *page, lv_draw_buf_t *dest, int32_t first, int32_t rows);
// Restore the geometry before resuming invalidations. A snapshot may have
// originated from a differently shifted live canvas.
void ui_snapshot_reveal(lv_obj_t *tiles, lv_obj_t **pages, unsigned count, int32_t x, int32_t y);

// A live capture can precede an already queued LVGL redraw. Replay its
// pending area when that image is next restored.
bool ui_snapshot_damage(lv_display_t *disp, int32_t top, int32_t bottom, lv_area_t *area);
