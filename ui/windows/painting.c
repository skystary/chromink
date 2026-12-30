#include "native.h"
#include <shlwapi.h>
#include <math.h>
#include <limits.h>

void *ink_image(const uint8_t *rgba, int w, int h) {
    GpBitmap *bitmap = NULL;
    if (w <= 0 || h <= 0 || w > INT_MAX / 4 ||
        GdipCreateBitmapFromScan0(w,h,0,PixelFormat32bppARGB,NULL,&bitmap) != Ok) return NULL;
    GpRect rect = {0,0,w,h};
    BitmapData data = {0};
    if (GdipBitmapLockBits(bitmap,&rect,ImageLockModeWrite,PixelFormat32bppARGB,&data) != Ok) {
        GdipDisposeImage((GpImage *)bitmap);
        return NULL;
    }
    for (int y=0; y<h; ++y) {
        uint8_t *row = (uint8_t *)data.Scan0 + (ptrdiff_t)y * data.Stride;
        for (int x=0; x<w; ++x, rgba+=4, row+=4) {
            row[0]=rgba[2]; row[1]=rgba[1]; row[2]=rgba[0]; row[3]=rgba[3];
        }
    }
    GdipBitmapUnlockBits(bitmap,&data);
    return bitmap;
}
void ink_release(void *image) { GdipDisposeImage(image); }
void ink_draw(void *ctx, void *image, InkRect r) {
    GdipDrawImageRectI(((Canvas *)ctx)->g,image,r.x,r.y,r.w,r.h);
}

static IStream *stream;
static GpBitmap *logo;
HICON ink_window_icon(void) {
    size_t length;
    const uint8_t *png = ink_logo(&length);
    HICON icon = NULL;
    if (png && (stream = SHCreateMemStream(png,(UINT)length)) &&
        GdipCreateBitmapFromStream(stream,&logo) == Ok) GdipCreateHICONFromBitmap(logo,&icon);
    return icon;
}
void ink_icon(void *ctx, InkRect r) { if (logo) ink_draw(ctx,logo,r); }
void ink_free_icon(void) {
    if (logo) GdipDisposeImage((GpImage *)logo);
    if (stream) IStream_Release(stream);
}

void ink_clip(void *ctx, InkRect r) {
    Canvas *c=ctx;
    if (c->depth++ < 16) {
        GdipSaveGraphics(c->g,&c->stack[c->depth-1]);
        GdipSetClipRectI(c->g,r.x,r.y,r.w,r.h,CombineModeIntersect);
    }
}
void ink_restore(void *ctx) {
    Canvas *c=ctx;
    if (c->depth && --c->depth < 16) GdipRestoreGraphics(c->g,c->stack[c->depth]);
}
void ink_rect(void *ctx, InkRect r, int radius, uint32_t argb, float stroke) {
    if (r.w<=0 || r.h<=0) return;
    GpGraphics *g=((Canvas *)ctx)->g;
    GpPath *path;
    if (GdipCreatePath(FillModeWinding,&path)!=Ok) return;
    int d=min(2*radius,min(r.w,r.h)), right=r.x+r.w-d, bottom=r.y+r.h-d;
    if (d>0) {
        GdipAddPathArcI(path,r.x,r.y,d,d,180,90);
        GdipAddPathArcI(path,right,r.y,d,d,270,90);
        GdipAddPathArcI(path,right,bottom,d,d,0,90);
        GdipAddPathArcI(path,r.x,bottom,d,d,90,90);
        GdipClosePathFigure(path);
    } else GdipAddPathRectangleI(path,r.x,r.y,r.w,r.h);
    if (stroke>0) {
        GpPen *pen;
        if (GdipCreatePen1(argb,stroke,UnitPixel,&pen)==Ok) {
            GdipDrawPath(g,pen,path); GdipDeletePen(pen);
        }
    } else {
        GpSolidFill *brush;
        if (GdipCreateSolidFill(argb,&brush)==Ok) {
            GdipFillPath(g,(GpBrush *)brush,path); GdipDeleteBrush((GpBrush *)brush);
        }
    }
    GdipDeletePath(path);
}
void ink_line(void *ctx,int x,int y,int x2,int y2,uint32_t color,float width) {
    GpPen *pen;
    if (GdipCreatePen1(color,width,UnitPixel,&pen)==Ok) {
        GdipDrawLineI(((Canvas *)ctx)->g,pen,x,y,x2,y2); GdipDeletePen(pen);
    }
}
void ink_ellipse(void *ctx,InkRect r,uint32_t color,bool fill) {
    GpGraphics *g=((Canvas *)ctx)->g;
    GpSolidFill *brush;
    GpPen *pen;
    if (fill && GdipCreateSolidFill(color,&brush)==Ok) {
        GdipFillEllipseI(g,(GpBrush *)brush,r.x,r.y,r.w,r.h);
        GdipDeleteBrush((GpBrush *)brush);
    } else if (!fill && GdipCreatePen1(color,1,UnitPixel,&pen)==Ok) {
        GdipDrawEllipseI(g,pen,r.x,r.y,r.w,r.h); GdipDeletePen(pen);
    }
}

int ink_text(void *ctx,const uint8_t *text,size_t len,InkRect r,InkText style) {
    if (!len || len>INT_MAX) return 0;
    GpGraphics *g=((Canvas *)ctx)->g;
    WCHAR *wide=malloc(len*sizeof(WCHAR));
    if (!wide) return 0;
    int n=MultiByteToWideChar(CP_UTF8,0,(const char *)text,(int)len,wide,(int)len);
    GpFontFamily *family=NULL;
    GpFont *font=NULL;
    GpStringFormat *format=NULL;
    RectF layout={(float)r.x,(float)r.y,r.w>0?(float)r.w:100000.f,r.h>0?(float)r.h:100000.f};
    RectF measured={0};
    if (GdipCreateFontFamilyFromName(L"Microsoft YaHei UI",NULL,&family)!=Ok)
        GdipGetGenericFontFamilySansSerif(&family);
    if (!family || GdipCreateFont(family,style.size,style.bold?FontStyleBold:FontStyleRegular,UnitPixel,&font)!=Ok ||
        GdipCreateStringFormat(style.wrap?0:StringFormatFlagsNoWrap,0,&format)!=Ok) goto end;
    if (style.center) GdipSetStringFormatAlign(format,StringAlignmentCenter);
    if (!style.wrap) GdipSetStringFormatLineAlign(format,StringAlignmentCenter);
    if (style.ellipsis) GdipSetStringFormatTrimming(format,StringTrimmingEllipsisCharacter);
    if (r.h) {
        GpSolidFill *brush;
        if (GdipCreateSolidFill(style.color,&brush)==Ok) {
            GdipDrawString(g,wide,n,font,&layout,format,(GpBrush *)brush);
            GdipDeleteBrush((GpBrush *)brush);
        }
    } else GdipMeasureString(g,wide,n,font,&layout,format,&measured,NULL,NULL);
end:
    if (format) GdipDeleteStringFormat(format);
    if (font) GdipDeleteFont(font);
    if (family) GdipDeleteFontFamily(family);
    free(wide);
    return (int)ceilf(style.wrap?measured.Height:measured.Width);
}
