#include "native.h"
#include <windowsx.h>
#include <commdlg.h>
#include <shellapi.h>
#include <math.h>

typedef struct { double x,y,width,height; } Frame;
extern void *ink_start(HWND hwnd, void *startup);
extern void ink_event(void *app, UINT msg, int x, int y, int value, int flags);
extern void ink_open(void *app, const WCHAR *path, size_t length);
extern void ink_paint(void *app, Canvas *canvas);
extern void ink_finish(void *app);

static HWND main_window;
static bool busy, pending;
static WINDOWPLACEMENT normal = { .length=sizeof(WINDOWPLACEMENT) };
static DWORD saved_style;

static void paint(HWND hwnd, void *app) {
    PAINTSTRUCT ps;
    HDC dc=BeginPaint(hwnd,&ps);
    RECT r;
    GetClientRect(hwnd,&r);
    HDC buffer=CreateCompatibleDC(dc);
    HBITMAP bmp=CreateCompatibleBitmap(dc,r.right,r.bottom);
    HGDIOBJ old=bmp ? SelectObject(buffer,bmp) : NULL;
    Canvas c={0};
    if (old && GdipCreateFromHDC(buffer,&c.g)==Ok) {
        GdipSetSmoothingMode(c.g,SmoothingModeAntiAlias);
        GdipSetTextRenderingHint(c.g,TextRenderingHintAntiAliasGridFit);
        GdipSetPixelOffsetMode(c.g,PixelOffsetModeHalf);
        ink_paint(app,&c);
        GdipDeleteGraphics(c.g);
        BitBlt(dc,0,0,r.right,r.bottom,buffer,0,0,SRCCOPY);
    }
    if (old) SelectObject(buffer,old);
    if (bmp) DeleteObject(bmp);
    if (buffer) DeleteDC(buffer);
    EndPaint(hwnd,&ps);
}

static LRESULT CALLBACK proc(HWND h,UINT msg,WPARAM wp,LPARAM lp) {
    void *app=(void *)GetWindowLongPtrW(h,GWLP_USERDATA);
    if (msg==WM_ERASEBKGND) return 1;
    if (msg==WM_GETMINMAXINFO && (GetWindowLongW(h,GWL_STYLE)&WS_CAPTION)) {
        ((MINMAXINFO *)lp)->ptMinTrackSize=(POINT){760,520};
        return 0;
    }
    if (!app) return DefWindowProcW(h,msg,wp,lp);
    // Modal system dialogs run a nested message loop. Never re-enter Rust
    // with a second mutable borrow of the viewer.
    if (busy) {
        if (msg==WM_APP+1 || msg==WM_PAINT) pending=true;
        if (msg==WM_PAINT) ValidateRect(h,NULL);
        if (msg==WM_CLOSE || msg==WM_PAINT || msg==WM_TIMER || msg>=WM_APP) return 0;
        return DefWindowProcW(h,msg,wp,lp);
    }
    busy=true;
    int flags=(GetKeyState(VK_SHIFT)<0) | ((GetKeyState(VK_CONTROL)<0)<<1) | ((GetKeyState(VK_MENU)<0)<<2);
    POINT point={GET_X_LPARAM(lp),GET_Y_LPARAM(lp)};
    switch (msg) {
        case WM_PAINT: paint(h,app); break;
        case WM_SIZE: InvalidateRect(h,NULL,FALSE); break;
        case WM_DROPFILES: {
            HDROP drop=(HDROP)wp;
            UINT n=DragQueryFileW(drop,0,NULL,0);
            WCHAR *path=calloc(n+1,sizeof(WCHAR));
            if (path && DragQueryFileW(drop,0,path,n+1)) ink_open(app,path,n);
            free(path); DragFinish(drop); break;
        }
        case WM_MOUSEWHEEL:
            ScreenToClient(h,&point);
            ink_event(app,msg,point.x,point.y,GET_WHEEL_DELTA_WPARAM(wp),flags); break;
        case WM_MOUSELEAVE: if (GetCapture()!=h) ink_event(app,WM_MOUSEMOVE,-1,-1,0,flags); break;
        case WM_LBUTTONDOWN: case WM_LBUTTONDBLCLK: case WM_LBUTTONUP:
        case WM_RBUTTONDOWN: case WM_MOUSEMOVE:
            if (msg==WM_MOUSEMOVE) {
                TRACKMOUSEEVENT tracking={sizeof(tracking),TME_LEAVE,h,0};
                TrackMouseEvent(&tracking);
            }
            if (msg==WM_LBUTTONDOWN || msg==WM_LBUTTONDBLCLK) SetCapture(h);
            if (msg==WM_LBUTTONUP) ReleaseCapture();
            ink_event(app,msg,point.x,point.y,0,flags); break;
        case WM_SYSKEYDOWN:
            if (wp==VK_F4) {PostMessageW(h,WM_CLOSE,0,0);break;}
            if (wp!='X') {busy=false;return DefWindowProcW(h,msg,wp,lp);}
            msg=WM_KEYDOWN;
            // fall through
        case WM_KEYDOWN: case WM_KEYUP: case WM_CHAR: case WM_TIMER:
        case WM_CLOSE: case WM_APP+1: case WM_APP+2:
            if (msg==WM_KEYDOWN && wp==VK_DELETE && (lp & (1L<<30))) break;
            ink_event(app,msg,0,0,(int)wp,flags); break;
        default: busy=false; return DefWindowProcW(h,msg,wp,lp);
    }
    busy=false;
    if (pending) {
        pending=false;
        PostMessageW(h,WM_APP+1,0,0); InvalidateRect(h,NULL,FALSE);
    }
    return 0;
}

bool ink_run(void *startup) {
    GdiplusStartupInput input={.GdiplusVersion=1};
    ULONG_PTR token;
    if (GdiplusStartup(&token,&input,NULL)!=Ok) return false;
    HRESULT com=OleInitialize(NULL);
    SetProcessDPIAware();
    HINSTANCE instance=GetModuleHandleW(NULL);
    WNDCLASSW cls={.style=CS_DBLCLKS|CS_HREDRAW|CS_VREDRAW,.lpfnWndProc=proc,
        .hInstance=instance,.hCursor=LoadCursorW(NULL,IDC_ARROW),
        .hIcon=ink_window_icon(),.lpszClassName=L"ChrominkViewer"};
    bool ok=false;
    if (!RegisterClassW(&cls)) goto cleanup;
    main_window=CreateWindowExW(WS_EX_ACCEPTFILES,cls.lpszClassName,L"Chromink · 描彩",
        WS_OVERLAPPEDWINDOW|WS_CLIPCHILDREN,CW_USEDEFAULT,CW_USEDEFAULT,1200,800,
        NULL,NULL,instance,NULL);
    if (!main_window) goto cleanup;
    void *app=ink_start(main_window,startup);
    if (app) {
        SetWindowLongPtrW(main_window,GWLP_USERDATA,(LONG_PTR)app);
        SetTimer(main_window,1,120,NULL);
        ShowWindow(main_window,SW_SHOW);
        MSG msg;
        int result;
        while ((result=GetMessageW(&msg,NULL,0,0))>0) {
            TranslateMessage(&msg); DispatchMessageW(&msg);
        }
        ok=result==0;
        KillTimer(main_window,1);
        SetWindowLongPtrW(main_window,GWLP_USERDATA,0);
        ink_finish(app);
    }
    DestroyWindow(main_window);
cleanup:
    UnregisterClassW(cls.lpszClassName,instance);
    if (cls.hIcon) DestroyIcon(cls.hIcon);
    ink_free_icon();
    if (SUCCEEDED(com)) OleUninitialize();
    GdiplusShutdown(token);
    return ok;
}

void ink_geometry(HWND h, int kind, Frame *f) {
    RECT r;
    if (kind==0) GetClientRect(h,&r);
    else if (kind==1) GetWindowRect(h,&r);
    else if (kind==2) {
        SetWindowPos(h,NULL,(int)f->x,(int)f->y,(int)f->width,(int)f->height,SWP_NOZORDER|SWP_NOACTIVATE);
        return;
    } else {
        POINT p={(int)f->x,(int)f->y};
        ClientToScreen(h,&p); f->x=p.x; f->y=p.y; return;
    }
    *f=(Frame){r.left,r.top,r.right-r.left,r.bottom-r.top};
}
void ink_window_action(HWND h, int action) {
    switch (action) {
        case 0: InvalidateRect(h,NULL,FALSE); break;
        case 1: ShowWindow(h,SW_MINIMIZE); break;
        case 2: ShowWindow(h,IsZoomed(h)?SW_RESTORE:SW_MAXIMIZE); break;
        case 3: case 4: SetWindowPos(h,action==3?HWND_TOPMOST:HWND_NOTOPMOST,0,0,0,0,SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE); break;
        case 5: PostQuitMessage(0); break;
    }
}
bool ink_fullscreen(HWND h) {
    if (!saved_style) {
        MONITORINFO m={.cbSize=sizeof(m)};
        if (!GetMonitorInfoW(MonitorFromWindow(h,MONITOR_DEFAULTTONEAREST),&m)) return false;
        GetWindowPlacement(h,&normal);
        saved_style=GetWindowLongW(h,GWL_STYLE);
        SetWindowLongW(h,GWL_STYLE,saved_style & ~WS_OVERLAPPEDWINDOW);
        RECT r=m.rcMonitor;
        SetWindowPos(h,NULL,r.left,r.top,r.right-r.left,r.bottom-r.top,SWP_FRAMECHANGED|SWP_NOZORDER);
        return true;
    }
    SetWindowLongW(h,GWL_STYLE,saved_style); saved_style=0;
    SetWindowPlacement(h,&normal);
    SetWindowPos(h,NULL,0,0,0,0,SWP_FRAMECHANGED|SWP_NOMOVE|SWP_NOSIZE|SWP_NOZORDER);
    return false;
}
void ink_borderless(HWND h,bool enabled) {
    LONG style=GetWindowLongW(h,GWL_STYLE);
    SetWindowLongW(h,GWL_STYLE,enabled ? style & ~WS_OVERLAPPEDWINDOW : style | WS_OVERLAPPEDWINDOW);
    SetWindowPos(h,NULL,0,0,0,0,SWP_FRAMECHANGED|SWP_NOMOVE|SWP_NOSIZE|SWP_NOZORDER);
}
void ink_clipboard(const WCHAR *text,size_t bytes) {
    if (!OpenClipboard(main_window)) return;
    HGLOBAL mem=GlobalAlloc(GMEM_MOVEABLE,bytes);
    void *p=mem ? GlobalLock(mem) : NULL;
    if (p) {
        memcpy(p,text,bytes); GlobalUnlock(mem);
        EmptyClipboard();
        if (SetClipboardData(CF_UNICODETEXT,mem)) mem=NULL;
    }
    if (mem) GlobalFree(mem);
    CloseClipboard();
}
int ink_unsaved(const WCHAR *text) {
    return MessageBoxW(main_window,text,L"Chromink",MB_YESNOCANCEL|MB_ICONQUESTION);
}
bool ink_dark(void) {
    DWORD light=1, size=sizeof(light);
    RegGetValueW(HKEY_CURRENT_USER,L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        L"AppsUseLightTheme",RRF_RT_REG_DWORD,NULL,&light,&size);
    return !light;
}
int ink_print(const uint8_t *rgba,int w,int h) {
    PRINTDLGW dlg={.lStructSize=sizeof(dlg),.hwndOwner=main_window,
        .Flags=PD_RETURNDC|PD_NOPAGENUMS|PD_NOSELECTION|PD_USEDEVMODECOPIESANDCOLLATE};
    BOOL selected=PrintDlgW(&dlg);
    int status=selected || CommDlgExtendedError() ? -1 : 0;
    if (dlg.hDevMode) GlobalFree(dlg.hDevMode);
    if (dlg.hDevNames) GlobalFree(dlg.hDevNames);
    if (!selected || !dlg.hDC) return status;
    HDC dc=dlg.hDC;
    int pw=GetDeviceCaps(dc,HORZRES),ph=GetDeviceCaps(dc,VERTRES);
    double scale=fmin((double)pw/w,(double)ph/h);
    int dw=(int)(w*scale),dh=(int)(h*scale);
    DOCINFOW doc={.cbSize=sizeof(doc),.lpszDocName=L"Chromink"};
    GpImage *image=ink_image(rgba,w,h);
    if (image && StartDocW(dc,&doc)>0) {
        GpGraphics *g=NULL;
        if (StartPage(dc)>0 && GdipCreateFromHDC(dc,&g)==Ok) {
            GdipSetPageUnit(g,UnitPixel);
            bool done=GdipDrawImageRectI(g,image,(pw-dw)/2,(ph-dh)/2,dw,dh)==Ok;
            GdipDeleteGraphics(g);
            if (done && EndPage(dc)>0 && EndDoc(dc)>0) status=1;
        }
        if (status<0) AbortDoc(dc);
    }
    if (image) ink_release(image);
    DeleteDC(dc);
    return status;
}
