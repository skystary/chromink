#pragma once
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

// Canvas coordinates are top-left, in window units. Colors are 0xAARRGGBB.
typedef struct { int x, y, w, h; } InkRect;
typedef struct { float size; uint32_t color; bool bold, center, wrap, ellipsis; } InkText;
void *ink_image(const uint8_t *rgba, int w, int h);
void ink_release(void *image);
void ink_draw(void *ctx, void *image, InkRect rect);
void ink_icon(void *ctx, InkRect rect);
void ink_clip(void *ctx, InkRect rect);
void ink_restore(void *ctx);
void ink_rect(void *ctx, InkRect rect, int radius, uint32_t color, float stroke);
void ink_ellipse(void *ctx, InkRect rect, uint32_t color, bool fill);
void ink_line(void *ctx, int x, int y, int x2, int y2, uint32_t color, float width);
// Draw and measure share the same text layout. A zero height only measures.
int ink_text(void *ctx, const uint8_t *text, size_t len, InkRect rect, InkText font);
