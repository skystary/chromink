#pragma once
#define UNICODE
#define _UNICODE
#define COBJMACROS
#include <windows.h>
#include <objidl.h>
#include <gdiplus.h>
#include "../painting.h"
typedef struct { GpGraphics *g; GraphicsState stack[16]; unsigned depth; } Canvas;
void ink_free_icon(void);
HICON ink_window_icon(void);
const unsigned char *ink_logo(size_t *size);
