// cc -std=c11 -O2 tests/test_frame_plan.c -o build/test_frame_plan
#include "../components/bsp_display/src/frame_plan.h"

#define CHECK(cond) do { if (!(cond)) return __LINE__; } while (0)
enum { W = 64, H = 80, N = W * H };
static uint32_t state = 0x51277U;
static uint32_t random_u32(void)
{
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    return state;
}

static uint32_t image[N], scan[3][N];
static frame_damage_t damage[3];

int main(void)
{
    frame_damage_t *d = &damage[0];
    frame_damage_add(d, (frame_rect_t){0,0,9,1});
    frame_damage_add(d, (frame_rect_t){20,0,439,1});
    frame_damage_add(d, (frame_rect_t){10,0,19,1});
    frame_damage_add(d, (frame_rect_t){12,0,13,1});
    CHECK(d->count == 1 && frame_pixels(d->rects[0]) == 880);
    frame_damage_add(d, (frame_rect_t){0,1,1,1919});
    CHECK(d->count == 2); // An L shape should not expand to a full frame.
    frame_damage_add(d, (frame_rect_t){0,0,439,1919});
    CHECK(frame_needs_full(d, 440 * 1920));
    frame_damage_reset(d, false);
    for (int i = 0; i <= FRAME_RECT_LIMIT; ++i) {
        frame_damage_add(d, (frame_rect_t){2*i,0,2*i,0});
    }
    CHECK(d->full);
    // Both content slices, the two-pixel status stripe and the footer must align.
    for (int split = 0; split <= 440; ++split) {
        int left = 440 - split;
        CHECK(frame_origin(0, left, 440, true) == split);
        CHECK(frame_origin(left, split, 440, true) == 0);
        CHECK(frame_origin(left, split, 440, false) == left);
    }
    CHECK(frame_origin(0, 1844, 1920, true) == 76);
    CHECK(frame_origin(0, 2, 1920, true) == 1918);
    CHECK(frame_origin(1844, 76, 1920, true) == 0);
    frame_footer_t footer;
    frame_footer_invalidate(&footer);
    for (unsigned i = 0; i < 3; ++i) {
        CHECK(frame_footer_pending(&footer, i));
        frame_footer_commit(&footer, i);
        CHECK(!frame_footer_pending(&footer, i));
    }
    frame_footer_invalidate(&footer); // footer changed, rotation or re-entry
    frame_footer_commit(&footer, 1);
    CHECK(frame_footer_pending(&footer, 0) && frame_footer_pending(&footer, 2));
    CHECK(!frame_footer_pending(&footer, 1));
    CHECK(frame_origin(2, 1842, 1920, true) == 76);

    // Simulate partial updates, rotation, skipped swaps and re-entry after swipes.
    bool rotated = false;
    int front = 0;
    unsigned partial = 0;
    for (unsigned frame = 0; frame < 4096; ++frame) {
        if (frame % 113 == 0) rotated = !rotated;
        if (frame % 113 == 0 || frame % 89 == 0) {
            for (int i = 0; i < 3; ++i) frame_damage_reset(&damage[i], true);
        }
        unsigned updates = 1 + random_u32() % 16;
        for (unsigned k = 0; k < updates; ++k) {
            int x = random_u32() % W, y = random_u32() % H;
            int w = 1 + random_u32() % 12, h = 1 + random_u32() % 14;
            frame_rect_t r = {x, y, x+w > W ? W-1 : x+w-1, y+h > H ? H-1 : y+h-1};
            for (int i = 0; i < 3; ++i) frame_damage_add(&damage[i], r);
            uint32_t ink = random_u32();
            for (int j = y; j <= r.y2; ++j)
                for (int i = x; i <= r.x2; ++i) image[j*W+i] = ink;
        }
        int back = (front + 1) % 3;
        d = &damage[back];
        if (frame % 71 == 5) {
            scan[back][0] ^= 1U;
            for (int i = 0; i < 3; ++i) frame_damage_reset(&damage[i], true);
            continue;
        }
        bool full = frame_needs_full(d, N);
        if (!full) partial++;
        for (int i = 0; i < (full ? 1 : d->count); ++i) {
            frame_rect_t r = full ? (frame_rect_t){0,0,W-1,H-1} : d->rects[i];
            CHECK(r.x1 >= 0 && r.y1 >= 0 && r.x2 < W && r.y2 < H);
            int dx = frame_origin(r.x1, r.x2-r.x1+1, W, rotated);
            int dy = frame_origin(r.y1, r.y2-r.y1+1, H, rotated);
            for (int y = r.y1; y <= r.y2; ++y)
                for (int x = r.x1; x <= r.x2; ++x) {
                    int ox = dx + (rotated ? r.x2-x : x-r.x1);
                    int oy = dy + (rotated ? r.y2-y : y-r.y1);
                    CHECK(ox >= 0 && ox < W && oy >= 0 && oy < H);
                    scan[back][oy * W + ox] = image[y * W + x];
                }
        }
        for (int i = 0; i < N; i++) CHECK(scan[back][rotated ? N-1-i : i] == image[i]);
        frame_damage_reset(d, false);
        front = back;
    }
    CHECK(partial > 3500);
    return 0;
}
