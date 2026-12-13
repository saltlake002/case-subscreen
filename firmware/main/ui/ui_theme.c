#include "ui_theme.h"

static const ui_palette_t s_pal_dark = {
    .bg         = 0x000000U,
    .surface    = 0x111216U,
    .surface_hi = 0x1A1C22U,
    .rule       = 0x252730U,
    .rule_dim   = 0x191A20U,
    .track      = 0x1D1F26U,
    .dot_off    = 0x17181DU,
    .ink        = 0xF5F5F2U,
    .silver     = 0xA6A8B0U,
    .muted      = 0x6E717CU,
    .dim        = 0x4D505CU,
};

static const ui_palette_t s_pal_light = {
    .bg         = 0xFFFFFFU,
    .surface    = 0xF4F5F7U,
    .surface_hi = 0xEAECEF,
    .rule       = 0xD4D6DCU,
    .rule_dim   = 0xE6E8ECU,
    .track      = 0xE2E4E9U,
    .dot_off    = 0xE5E7ECU,
    .ink        = 0x111214U,
    .silver     = 0x4C4E56U,
    .muted      = 0x747780U,
    .dim        = 0x9CA0AAU,
};

static bool s_light_theme = false;

void ui_theme_set_light(bool light) { s_light_theme = light; }
bool ui_theme_is_light(void) { return s_light_theme; }
const ui_palette_t *ui_theme_palette(void) { return s_light_theme ? &s_pal_light : &s_pal_dark; }
