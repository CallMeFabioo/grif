// The Windows side of the ports in `src/native.blood`.
//
// Everything policy-related (timing, masks, queues, limits) lives in Blood. This file only
// wraps what needs COM/WinRT or Win32 structs: monitors, Windows Graphics Capture, WinHTTP,
// Shell file actions, the sign-in registry value, the tray icon, global shortcuts,
// overlay windows, one running copy, finishing touches for pkg/ui's windows and the input shown by
// the demo effects. Slices arrive as `(pointer, size_t)`; handles cross the boundary as `uint64_t`.
#include <initguid.h>
#include <windows.h>
#include <commctrl.h>
#include <d3d11.h>
#include <dwmapi.h>
#include <dxgi.h>
#include <imm.h>
#include <math.h>
#include <ole2.h>
#include <oleacc.h>
#include <roapi.h>
#include <shellapi.h>
#include <shellscalingapi.h>
#include <shlguid.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <winhttp.h>
#include <winstring.h>
#include <windows.graphics.capture.h>

// ---- Desktop -----------------------------------------------------------------------------

void grif_enable_dpi_awareness(void) {
    // Fails when already set, which is fine.
    (void)SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
}

int64_t grif_monitor_at(int32_t x, int32_t y) {
    POINT p = {x, y};
    return (int64_t)(intptr_t)MonitorFromPoint(p, MONITOR_DEFAULTTONULL);
}

typedef struct {
    int64_t *out;
    size_t len;
    int32_t count;
} MonitorList;

static BOOL CALLBACK monitor_visit(HMONITOR monitor, HDC dc, LPRECT rect, LPARAM l) {
    MonitorList *list = (MonitorList *)l;
    (void)dc;
    (void)rect;
    if ((size_t)list->count >= list->len) return FALSE;
    list->out[list->count++] = (int64_t)(intptr_t)monitor;
    return TRUE;
}

// Fills the handles of the monitors, as many as fit, and returns how many.
int32_t grif_monitors(int64_t *out, size_t len) {
    MonitorList list = {out, len, 0};
    EnumDisplayMonitors(NULL, NULL, monitor_visit, (LPARAM)&list);
    return list.count;
}

// Fills `[left, top, width, height, dpi]`; 0 when the monitor no longer exists.
int32_t grif_monitor_geometry(int64_t monitor, int32_t *out, size_t len) {
    MONITORINFO info = {.cbSize = sizeof info};
    HMONITOR h = (HMONITOR)(intptr_t)monitor;
    if (len < 5 || !GetMonitorInfoW(h, &info)) return 0;
    UINT dx = 96, dy = 96;
    if (FAILED(GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &dx, &dy))) dx = 96;
    out[0] = info.rcMonitor.left;
    out[1] = info.rcMonitor.top;
    out[2] = info.rcMonitor.right - info.rcMonitor.left;
    out[3] = info.rcMonitor.bottom - info.rcMonitor.top;
    out[4] = (int32_t)dx;
    return 1;
}

// Fills `[x, y]` in global physical pixels; 0 when Windows does not tell.
int32_t grif_cursor(int32_t *out, size_t len) {
    POINT p;
    if (len < 2 || !GetCursorPos(&p)) return 0;
    out[0] = p.x;
    out[1] = p.y;
    return 1;
}

// Fills `[year, month, day, hour, minute, second]`.
void grif_local_time(uint16_t *out, size_t len) {
    SYSTEMTIME t;
    GetLocalTime(&t);
    if (len < 6) return;
    out[0] = t.wYear;
    out[1] = t.wMonth;
    out[2] = t.wDay;
    out[3] = t.wHour;
    out[4] = t.wMinute;
    out[5] = t.wSecond;
}

// The performance counter in 100 ns units, the base of the frames' SystemRelativeTime.
int64_t grif_ticks(void) {
    LARGE_INTEGER c, f;
    QueryPerformanceCounter(&c);
    QueryPerformanceFrequency(&f);
    int64_t whole = c.QuadPart / f.QuadPart;
    int64_t part = c.QuadPart % f.QuadPart;
    return whole * 10000000 + part * 10000000 / f.QuadPart;
}

// ---- Windows Graphics Capture ------------------------------------------------------------

typedef __x_ABI_CWindows_CGraphics_CCapture_CIGraphicsCaptureItem CaptureItem;
typedef __x_ABI_CWindows_CGraphics_CCapture_CIDirect3D11CaptureFramePool FramePool;
typedef __x_ABI_CWindows_CGraphics_CCapture_CIDirect3D11CaptureFramePoolStatics2 PoolStatics;
typedef __x_ABI_CWindows_CGraphics_CCapture_CIDirect3D11CaptureFrame CaptureFrame;
typedef __x_ABI_CWindows_CGraphics_CCapture_CIGraphicsCaptureSession CaptureSession;
typedef __x_ABI_CWindows_CGraphics_CCapture_CIGraphicsCaptureSession2 CaptureSession2;
typedef __x_ABI_CWindows_CGraphics_CCapture_CIGraphicsCaptureSession3 CaptureSession3;
typedef __x_ABI_CWindows_CGraphics_CDirectX_CDirect3D11_CIDirect3DDevice WinrtDevice;
typedef __x_ABI_CWindows_CGraphics_CDirectX_CDirect3D11_CIDirect3DSurface WinrtSurface;
typedef __x_ABI_CWindows_CFoundation_CIClosable Closable;
typedef __FITypedEventHandler_2_Windows__CGraphics__CCapture__CDirect3D11CaptureFramePool_IInspectable FrameHandler;
typedef __FITypedEventHandler_2_Windows__CGraphics__CCapture__CGraphicsCaptureItem_IInspectable ClosedHandler;

static const IID ID_CaptureItem = {0x79c3f95b, 0x31f7, 0x4ec2, {0xa4, 0x64, 0x63, 0x2e, 0xf5, 0xd3, 0x07, 0x60}};
static const IID ID_ItemInterop = {0x3628e81b, 0x3cac, 0x4c60, {0xb7, 0xf4, 0x23, 0xce, 0x0e, 0x0c, 0x33, 0x56}};
static const IID ID_PoolStatics = {0x589b103f, 0x6bbc, 0x5df5, {0xa9, 0x91, 0x02, 0xe2, 0x8b, 0x3b, 0x66, 0xd5}};
static const IID ID_Session2 = {0x2c39ae40, 0x7d2e, 0x5044, {0x80, 0x4e, 0x8b, 0x67, 0x99, 0xd4, 0xcf, 0x9e}};
static const IID ID_Session3 = {0xf2cdd966, 0x22ae, 0x5ea1, {0x95, 0x96, 0x3a, 0x28, 0x93, 0x44, 0xc3, 0xbe}};
static const IID ID_WinrtDevice = {0xa37624ab, 0x8d5f, 0x4650, {0x9d, 0x3e, 0x9e, 0xae, 0x3d, 0x9b, 0xc6, 0x70}};
static const IID ID_DxgiAccess = {0xa9b3d012, 0x3df2, 0x4ee3, {0xb8, 0xd1, 0x86, 0x95, 0xf4, 0x57, 0xd3, 0xc1}};
static const IID ID_FrameHandler = {0x51a947f7, 0x79cf, 0x5a3e, {0xa3, 0xa5, 0x12, 0x89, 0xcf, 0xa6, 0xdf, 0xe8}};
static const IID ID_ClosedHandler = {0xe9c610c0, 0xa68c, 0x5bd9, {0x80, 0x21, 0x85, 0x89, 0x34, 0x6e, 0xee, 0xe2}};
static const IID ID_Closable = {0x30d5a829, 0x7fa4, 0x4026, {0x83, 0xbb, 0xd7, 0x5b, 0xae, 0x4e, 0xa9, 0x9e}};

// The interop interfaces only have C++ declarations in the SDK.
typedef struct ItemInterop ItemInterop;
typedef struct {
    HRESULT(STDMETHODCALLTYPE *QueryInterface)(ItemInterop *, REFIID, void **);
    ULONG(STDMETHODCALLTYPE *AddRef)(ItemInterop *);
    ULONG(STDMETHODCALLTYPE *Release)(ItemInterop *);
    HRESULT(STDMETHODCALLTYPE *CreateForWindow)(ItemInterop *, HWND, REFIID, void **);
    HRESULT(STDMETHODCALLTYPE *CreateForMonitor)(ItemInterop *, HMONITOR, REFIID, void **);
} ItemInteropVtbl;
struct ItemInterop {
    const ItemInteropVtbl *lpVtbl;
};

typedef struct DxgiAccess DxgiAccess;
typedef struct {
    HRESULT(STDMETHODCALLTYPE *QueryInterface)(DxgiAccess *, REFIID, void **);
    ULONG(STDMETHODCALLTYPE *AddRef)(DxgiAccess *);
    ULONG(STDMETHODCALLTYPE *Release)(DxgiAccess *);
    HRESULT(STDMETHODCALLTYPE *GetInterface)(DxgiAccess *, REFIID, void **);
} DxgiAccessVtbl;
struct DxgiAccess {
    const DxgiAccessVtbl *lpVtbl;
};

HRESULT WINAPI CreateDirect3D11DeviceFromDXGIDevice(IDXGIDevice *, IInspectable **);

// Both event handlers share one layout: IUnknown plus Invoke(sender, args). The handler owns its
// event handle, so a callback racing with teardown never touches the freed capture.
typedef struct Signal Signal;
typedef struct {
    HRESULT(STDMETHODCALLTYPE *QueryInterface)(Signal *, REFIID, void **);
    ULONG(STDMETHODCALLTYPE *AddRef)(Signal *);
    ULONG(STDMETHODCALLTYPE *Release)(Signal *);
    HRESULT(STDMETHODCALLTYPE *Invoke)(Signal *, void *, IInspectable *);
} SignalVtbl;
struct Signal {
    const SignalVtbl *lpVtbl;
    volatile LONG refs;
    volatile LONG fired;
    HANDLE event;
    IID iid;
};

static HRESULT STDMETHODCALLTYPE signal_query(Signal *s, REFIID iid, void **out) {
    if (out == NULL) return E_POINTER;
    if (IsEqualIID(iid, &IID_IUnknown) || IsEqualIID(iid, &IID_IAgileObject) || IsEqualIID(iid, &s->iid)) {
        InterlockedIncrement(&s->refs);
        *out = s;
        return S_OK;
    }
    *out = NULL;
    return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE signal_add_ref(Signal *s) {
    return (ULONG)InterlockedIncrement(&s->refs);
}

static ULONG STDMETHODCALLTYPE signal_release(Signal *s) {
    LONG left = InterlockedDecrement(&s->refs);
    if (left == 0) {
        CloseHandle(s->event);
        free(s);
    }
    return (ULONG)left;
}

static HRESULT STDMETHODCALLTYPE signal_invoke(Signal *s, void *sender, IInspectable *args) {
    (void)sender;
    (void)args;
    InterlockedExchange(&s->fired, 1);
    SetEvent(s->event);
    return S_OK;
}

static const SignalVtbl SIGNAL_VTBL = {signal_query, signal_add_ref, signal_release, signal_invoke};

static Signal *signal_new(HANDLE event, const IID *iid) {
    Signal *s = calloc(1, sizeof *s);
    if (s == NULL) return NULL;
    HANDLE self = GetCurrentProcess();
    if (!DuplicateHandle(self, event, self, &s->event, 0, FALSE, DUPLICATE_SAME_ACCESS)) {
        free(s);
        return NULL;
    }
    s->lpVtbl = &SIGNAL_VTBL;
    s->refs = 1;
    s->iid = *iid;
    return s;
}

typedef struct {
    HANDLE event;
    Signal *arrived;
    Signal *closed;
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    ID3D11Texture2D *staging;
    WinrtDevice *winrt_device;
    CaptureItem *item;
    FramePool *pool;
    CaptureSession *session;
    EventRegistrationToken arrived_token;
    EventRegistrationToken closed_token;
    uint32_t x, y, w, h;
    // The monitor when the capture started.
    __x_ABI_CWindows_CGraphics_CSizeInt32 size;
} Capture;

#define RELEASE(p)                    \
    do {                              \
        if ((p) != NULL) {            \
            (p)->lpVtbl->Release(p);  \
            (p) = NULL;               \
        }                             \
    } while (0)

static void close_object(IUnknown *object) {
    Closable *closable = NULL;
    if (object != NULL && SUCCEEDED(object->lpVtbl->QueryInterface(object, &ID_Closable, (void **)&closable))) {
        closable->lpVtbl->Close(closable);
        closable->lpVtbl->Release(closable);
    }
}

void grif_capture_stop(uint64_t handle) {
    Capture *c = (Capture *)(uintptr_t)handle;
    if (c == NULL) return;
    if (c->pool != NULL && c->arrived_token.value != 0) c->pool->lpVtbl->remove_FrameArrived(c->pool, c->arrived_token);
    if (c->item != NULL && c->closed_token.value != 0) c->item->lpVtbl->remove_Closed(c->item, c->closed_token);
    close_object((IUnknown *)c->session);
    close_object((IUnknown *)c->pool);
    RELEASE(c->session);
    RELEASE(c->pool);
    RELEASE(c->item);
    RELEASE(c->arrived);
    RELEASE(c->closed);
    RELEASE(c->staging);
    RELEASE(c->winrt_device);
    RELEASE(c->context);
    RELEASE(c->device);
    if (c->event != NULL) CloseHandle(c->event);
    free(c);
}

static HRESULT activation_factory(const wchar_t *name, REFIID iid, void **out) {
    HSTRING text = NULL;
    HRESULT hr = WindowsCreateString(name, (UINT32)wcslen(name), &text);
    if (SUCCEEDED(hr)) hr = RoGetActivationFactory(text, iid, out);
    WindowsDeleteString(text);
    return hr;
}

// A graphics device takes a quarter of a second to open, so one is opened while the user still
// chooses the area. It is only a head start: without it the capture opens its own.
static SRWLOCK spare_lock = SRWLOCK_INIT;
static ID3D11Device *spare_device;
static ID3D11DeviceContext *spare_context;
static bool spare_wanted, spare_opening;

static HRESULT open_device(ID3D11Device **device, ID3D11DeviceContext **context) {
    const D3D_DRIVER_TYPE kinds[] = {D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
    HRESULT hr = E_FAIL;
    for (int i = 0; i < 2 && *device == NULL; i++) {
        hr = D3D11CreateDevice(NULL, kinds[i], NULL, D3D11_CREATE_DEVICE_BGRA_SUPPORT, NULL, 0, D3D11_SDK_VERSION,
                               device, NULL, context);
    }
    return hr;
}

static HRESULT create_device(Capture *c) {
    AcquireSRWLockExclusive(&spare_lock);
    c->device = spare_device;
    c->context = spare_context;
    spare_device = NULL;
    spare_context = NULL;
    spare_wanted = false;
    ReleaseSRWLockExclusive(&spare_lock);
    // The driver may have restarted meanwhile.
    if (c->device != NULL && c->device->lpVtbl->GetDeviceRemovedReason(c->device) != S_OK) {
        RELEASE(c->context);
        RELEASE(c->device);
    }
    HRESULT hr = c->device != NULL ? S_OK : open_device(&c->device, &c->context);
    if (FAILED(hr)) return hr;
    IDXGIDevice *dxgi = NULL;
    IInspectable *inspectable = NULL;
    hr = c->device->lpVtbl->QueryInterface(c->device, &IID_IDXGIDevice, (void **)&dxgi);
    if (SUCCEEDED(hr)) hr = CreateDirect3D11DeviceFromDXGIDevice(dxgi, &inspectable);
    if (SUCCEEDED(hr)) hr = inspectable->lpVtbl->QueryInterface(inspectable, &ID_WinrtDevice, (void **)&c->winrt_device);
    RELEASE(inspectable);
    RELEASE(dxgi);
    if (FAILED(hr)) return hr;
    D3D11_TEXTURE2D_DESC desc = {
        .Width = c->w,
        .Height = c->h,
        .MipLevels = 1,
        .ArraySize = 1,
        .Format = DXGI_FORMAT_R8G8B8A8_UNORM,
        .SampleDesc = {1, 0},
        .Usage = D3D11_USAGE_STAGING,
        .CPUAccessFlags = D3D11_CPU_ACCESS_READ,
    };
    return c->device->lpVtbl->CreateTexture2D(c->device, &desc, NULL, &c->staging);
}

static HRESULT start_session(Capture *c, HMONITOR monitor, bool cursor) {
    ItemInterop *interop = NULL;
    HRESULT hr = activation_factory(RuntimeClass_Windows_Graphics_Capture_GraphicsCaptureItem, &ID_ItemInterop, (void **)&interop);
    if (SUCCEEDED(hr)) hr = interop->lpVtbl->CreateForMonitor(interop, monitor, &ID_CaptureItem, (void **)&c->item);
    RELEASE(interop);
    if (FAILED(hr)) return hr;

    hr = c->item->lpVtbl->get_Size(c->item, &c->size);
    if (FAILED(hr)) return hr;
    if ((uint64_t)c->x + c->w > (uint64_t)c->size.Width || (uint64_t)c->y + c->h > (uint64_t)c->size.Height) return E_BOUNDS;

    PoolStatics *statics = NULL;
    hr = activation_factory(RuntimeClass_Windows_Graphics_Capture_Direct3D11CaptureFramePool, &ID_PoolStatics, (void **)&statics);
    if (SUCCEEDED(hr)) {
        hr = statics->lpVtbl->CreateFreeThreaded(statics, c->winrt_device, (int)DXGI_FORMAT_R8G8B8A8_UNORM, 2, c->size, &c->pool);
    }
    RELEASE(statics);
    if (FAILED(hr)) return hr;

    c->arrived = signal_new(c->event, &ID_FrameHandler);
    c->closed = signal_new(c->event, &ID_ClosedHandler);
    if (c->arrived == NULL || c->closed == NULL) return E_OUTOFMEMORY;
    hr = c->pool->lpVtbl->add_FrameArrived(c->pool, (FrameHandler *)c->arrived, &c->arrived_token);
    if (SUCCEEDED(hr)) hr = c->item->lpVtbl->add_Closed(c->item, (ClosedHandler *)c->closed, &c->closed_token);
    if (SUCCEEDED(hr)) hr = c->pool->lpVtbl->CreateCaptureSession(c->pool, c->item, &c->session);
    if (FAILED(hr)) return hr;

    // Hiding the cursor is a privacy choice: refuse to start when the system cannot honor it.
    CaptureSession2 *session2 = NULL;
    hr = c->session->lpVtbl->QueryInterface(c->session, &ID_Session2, (void **)&session2);
    if (SUCCEEDED(hr)) hr = session2->lpVtbl->put_IsCursorCaptureEnabled(session2, cursor);
    RELEASE(session2);
    if (FAILED(hr) && !cursor) return hr;

    // No yellow border when the system allows it; otherwise the default.
    CaptureSession3 *session3 = NULL;
    if (SUCCEEDED(c->session->lpVtbl->QueryInterface(c->session, &ID_Session3, (void **)&session3))) {
        (void)session3->lpVtbl->put_IsBorderRequired(session3, FALSE);
        RELEASE(session3);
    }
    return c->session->lpVtbl->StartCapture(c->session);
}

// Keeps the multithreaded apartment alive for every thread that touches a capture.
static BOOL CALLBACK keep_mta(INIT_ONCE *once, void *param, void **context) {
    (void)once, (void)param, (void)context;
    CO_MTA_USAGE_COOKIE cookie;
    return SUCCEEDED(CoIncrementMTAUsage(&cookie));
}

static INIT_ONCE mta = INIT_ONCE_STATIC_INIT;

static void CALLBACK open_spare(PTP_CALLBACK_INSTANCE instance, void *param) {
    (void)instance, (void)param;
    ID3D11Device *device = NULL;
    ID3D11DeviceContext *context = NULL;
    (void)open_device(&device, &context);
    // Loads the capture library too.
    if (InitOnceExecuteOnce(&mta, keep_mta, NULL, NULL)) {
        ItemInterop *interop = NULL;
        PoolStatics *statics = NULL;
        (void)activation_factory(RuntimeClass_Windows_Graphics_Capture_GraphicsCaptureItem, &ID_ItemInterop, (void **)&interop);
        (void)activation_factory(RuntimeClass_Windows_Graphics_Capture_Direct3D11CaptureFramePool, &ID_PoolStatics, (void **)&statics);
        RELEASE(interop);
        RELEASE(statics);
    }
    AcquireSRWLockExclusive(&spare_lock);
    spare_opening = false;
    if (spare_wanted && spare_device == NULL) {
        spare_device = device;
        spare_context = context;
        device = NULL;
        context = NULL;
    }
    ReleaseSRWLockExclusive(&spare_lock);
    RELEASE(context);
    RELEASE(device);
}

// Gets ready for a capture that will probably start soon, or drops what that prepared. Returns
// at once; any thread.
void grif_capture_warm(uint32_t on) {
    ID3D11Device *device = NULL;
    ID3D11DeviceContext *context = NULL;
    AcquireSRWLockExclusive(&spare_lock);
    spare_wanted = on != 0;
    if (on == 0) {
        device = spare_device;
        context = spare_context;
        spare_device = NULL;
        spare_context = NULL;
    } else if (spare_device == NULL && !spare_opening) {
        spare_opening = TrySubmitThreadpoolCallback(open_spare, NULL, NULL) != 0;
    }
    ReleaseSRWLockExclusive(&spare_lock);
    RELEASE(context);
    RELEASE(device);
}

// Starts capturing the `w` x `h` crop at `x, y` of a monitor. Returns an HRESULT; on success
// `*out` is a handle for `grif_capture_next` and `grif_capture_stop`.
int32_t grif_capture_start(int64_t monitor, uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint32_t cursor, uint64_t *out) {
    *out = 0;
    if (w == 0 || h == 0) return E_INVALIDARG;
    if (!InitOnceExecuteOnce(&mta, keep_mta, NULL, NULL)) return E_FAIL;
    Capture *c = calloc(1, sizeof *c);
    if (c == NULL) return E_OUTOFMEMORY;
    c->x = x;
    c->y = y;
    c->w = w;
    c->h = h;
    c->event = CreateEventW(NULL, FALSE, FALSE, NULL);
    HRESULT hr = c->event == NULL ? HRESULT_FROM_WIN32(GetLastError()) : create_device(c);
    if (SUCCEEDED(hr)) hr = start_session(c, (HMONITOR)(intptr_t)monitor, cursor != 0);
    if (FAILED(hr)) {
        grif_capture_stop((uint64_t)(uintptr_t)c);
        return hr;
    }
    *out = (uint64_t)(uintptr_t)c;
    return S_OK;
}

enum { NEXT_NONE = 0, NEXT_FRAME = 1, NEXT_CLOSED = -1, NEXT_RESIZED = -2, NEXT_FAILED = -3 };

// Copies the crop out of the GPU as tightly packed opaque RGBA. The padded readback never
// leaves this function.
static int32_t read_frame(Capture *c, CaptureFrame *frame, uint8_t *out, int64_t *ticks) {
    __x_ABI_CWindows_CGraphics_CSizeInt32 size;
    if (FAILED(frame->lpVtbl->get_ContentSize(frame, &size))) return NEXT_FAILED;
    // Even when the crop still fits, it shows another part of the desktop.
    if (size.Width != c->size.Width || size.Height != c->size.Height) return NEXT_RESIZED;
    __x_ABI_CWindows_CFoundation_CTimeSpan time;
    if (FAILED(frame->lpVtbl->get_SystemRelativeTime(frame, &time))) return NEXT_FAILED;
    *ticks = time.Duration;

    WinrtSurface *surface = NULL;
    DxgiAccess *access = NULL;
    ID3D11Texture2D *texture = NULL;
    HRESULT hr = frame->lpVtbl->get_Surface(frame, &surface);
    if (SUCCEEDED(hr)) hr = surface->lpVtbl->QueryInterface(surface, &ID_DxgiAccess, (void **)&access);
    if (SUCCEEDED(hr)) hr = access->lpVtbl->GetInterface(access, &IID_ID3D11Texture2D, (void **)&texture);
    if (SUCCEEDED(hr)) {
        D3D11_BOX box = {c->x, c->y, 0, c->x + c->w, c->y + c->h, 1};
        c->context->lpVtbl->CopySubresourceRegion(c->context, (ID3D11Resource *)c->staging, 0, 0, 0, 0,
                                                  (ID3D11Resource *)texture, 0, &box);
        D3D11_MAPPED_SUBRESOURCE map;
        hr = c->context->lpVtbl->Map(c->context, (ID3D11Resource *)c->staging, 0, D3D11_MAP_READ, 0, &map);
        if (SUCCEEDED(hr)) {
            size_t row = (size_t)c->w * 4;
            for (uint32_t y = 0; y < c->h; y++) {
                uint8_t *line = out + y * row;
                memcpy(line, (const uint8_t *)map.pData + (size_t)y * map.RowPitch, row);
                for (size_t a = 3; a < row; a += 4) line[a] = 255;
            }
            c->context->lpVtbl->Unmap(c->context, (ID3D11Resource *)c->staging, 0);
        }
    }
    RELEASE(texture);
    RELEASE(access);
    RELEASE(surface);
    return SUCCEEDED(hr) ? NEXT_FRAME : NEXT_FAILED;
}

// Waits up to `timeout_ms` for the next frame and writes it to `out` (exactly w * h * 4 bytes).
// One thread at a time.
int32_t grif_capture_next(uint64_t handle, uint32_t timeout_ms, uint8_t *out, size_t len, int64_t *ticks) {
    Capture *c = (Capture *)(uintptr_t)handle;
    *ticks = 0;
    if (c == NULL || len != (size_t)c->w * c->h * 4) return NEXT_FAILED;
    for (int waited = 0; waited < 2; waited++) {
        if (InterlockedCompareExchange(&c->closed->fired, 0, 0) != 0) return NEXT_CLOSED;
        CaptureFrame *frame = NULL;
        if (FAILED(c->pool->lpVtbl->TryGetNextFrame(c->pool, &frame))) return NEXT_FAILED;
        if (frame != NULL) {
            int32_t result = read_frame(c, frame, out, ticks);
            close_object((IUnknown *)frame);
            frame->lpVtbl->Release(frame);
            return result;
        }
        if (waited == 0) WaitForSingleObject(c->event, timeout_ms);
    }
    return NEXT_NONE;
}

// ---- HTTPS -------------------------------------------------------------------------------

// Milliseconds for name resolution, connecting, sending and each wait for data.
#define HTTP_TIMEOUT_MS 30000

typedef struct {
    HINTERNET session, connection, request;
} Http;

void grif_http_close(uint64_t handle) {
    Http *http = (Http *)(uintptr_t)handle;
    if (http == NULL) return;
    if (http->request != NULL) WinHttpCloseHandle(http->request);
    if (http->connection != NULL) WinHttpCloseHandle(http->connection);
    if (http->session != NULL) WinHttpCloseHandle(http->session);
    free(http);
}

static wchar_t *wide(const uint8_t *text, size_t len) {
    // An embedded NUL would silently shorten a path or a URL.
    if (len > INT_MAX || (len != 0 && memchr(text, 0, len) != NULL)) return NULL;
    int n = len == 0 ? 0 : MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)text, (int)len, NULL, 0);
    if (len != 0 && n == 0) return NULL;
    wchar_t *out = calloc((size_t)n + 1, sizeof *out);
    if (out != NULL && n > 0) MultiByteToWideChar(CP_UTF8, 0, (const char *)text, (int)len, out, n);
    return out;
}

static bool http_number(HINTERNET request, DWORD query, DWORD *value) {
    DWORD size = sizeof *value;
    return WinHttpQueryHeaders(request, query | WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_HEADER_NAME_BY_INDEX, value, &size,
                               WINHTTP_NO_HEADER_INDEX);
}

// Sends `GET https://host:port/path`. Returns 0 or a Win32 error. On success `*out` is a handle,
// `*status` the HTTP status and `*length` the declared body length or -1. WinHTTP's default
// policy refuses redirects from https to http.
uint32_t grif_http_get(const uint8_t *host, size_t host_len, uint16_t port, const uint8_t *path, size_t path_len,
                           const uint8_t *agent, size_t agent_len, uint64_t *out, uint32_t *status, int64_t *length) {
    *out = 0;
    *status = 0;
    *length = -1;
    Http *http = calloc(1, sizeof *http);
    wchar_t *host_w = wide(host, host_len), *path_w = wide(path, path_len), *agent_w = wide(agent, agent_len);
    DWORD error = ERROR_INVALID_PARAMETER;
    if (http != NULL && host_w != NULL && path_w != NULL && agent_w != NULL) {
        bool ok = (http->session = WinHttpOpen(agent_w, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_NO_PROXY_NAME,
                                               WINHTTP_NO_PROXY_BYPASS, 0)) != NULL &&
                  WinHttpSetTimeouts(http->session, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS) &&
                  (http->connection = WinHttpConnect(http->session, host_w, port, 0)) != NULL &&
                  (http->request = WinHttpOpenRequest(http->connection, L"GET", path_w, NULL, WINHTTP_NO_REFERER,
                                                      WINHTTP_DEFAULT_ACCEPT_TYPES, WINHTTP_FLAG_SECURE)) != NULL &&
                  WinHttpSendRequest(http->request, WINHTTP_NO_ADDITIONAL_HEADERS, 0, WINHTTP_NO_REQUEST_DATA, 0, 0, 0) &&
                  WinHttpReceiveResponse(http->request, NULL);
        error = ok ? 0 : GetLastError();
        if (!ok && error == 0) error = ERROR_GEN_FAILURE;
    }
    free(host_w);
    free(path_w);
    free(agent_w);
    if (error != 0) {
        grif_http_close((uint64_t)(uintptr_t)http);
        return error;
    }
    DWORD value = 0;
    if (http_number(http->request, WINHTTP_QUERY_STATUS_CODE, &value)) *status = value;
    if (http_number(http->request, WINHTTP_QUERY_CONTENT_LENGTH, &value)) *length = value;
    *out = (uint64_t)(uintptr_t)http;
    return 0;
}

// Reads body bytes; `*read` is 0 at the end. Returns 0 or a Win32 error.
uint32_t grif_http_read(uint64_t handle, uint8_t *out, size_t len, uint32_t *read) {
    Http *http = (Http *)(uintptr_t)handle;
    DWORD n = 0;
    *read = 0;
    if (http == NULL) return ERROR_INVALID_HANDLE;
    if (!WinHttpReadData(http->request, out, len > MAXDWORD ? MAXDWORD : (DWORD)len, &n)) return GetLastError();
    *read = n;
    return 0;
}
// ---- Files -------------------------------------------------------------------------------

// The system's text for a Win32 error or an HRESULT, as UTF-8 without the final line break.
// Returns the number of bytes written.
size_t grif_error_text(uint32_t code, uint8_t *out, size_t len) {
    wchar_t text[512];
    DWORD n = FormatMessageW(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, NULL, code, 0, text, 512, NULL);
    while (n > 0 && (text[n - 1] == L'\r' || text[n - 1] == L'\n' || text[n - 1] == L' ')) n--;
    if (n == 0 || len > INT_MAX) return 0;
    return (size_t)WideCharToMultiByte(CP_UTF8, 0, text, (int)n, (char *)out, (int)len, NULL, NULL);
}

// Renames within a volume and refuses to replace an existing entry, even one created
// concurrently. Returns 0 or a Win32 error.
uint32_t grif_move_new(const uint8_t *from, size_t from_len, const uint8_t *to, size_t to_len) {
    wchar_t *source = wide(from, from_len), *target = wide(to, to_len);
    DWORD error = ERROR_INVALID_NAME;
    if (source != NULL && target != NULL) error = MoveFileExW(source, target, 0) ? 0 : GetLastError();
    free(source);
    free(target);
    return error;
}

static wchar_t *full_path(const uint8_t *path, size_t len) {
    wchar_t *relative = wide(path, len), *full = NULL;
    DWORD n = relative == NULL ? 0 : GetFullPathNameW(relative, 0, NULL, NULL);
    if (n != 0) full = calloc(n, sizeof *full);
    if (full != NULL && GetFullPathNameW(relative, n, full, NULL) >= n) {
        free(full);
        full = NULL;
    }
    free(relative);
    return full;
}

static uint32_t shell_open(const wchar_t *file, const wchar_t *arguments) {
    // Values above 32 mean success.
    INT_PTR code = (INT_PTR)ShellExecuteW(NULL, L"open", file, arguments, NULL, SW_SHOWNORMAL);
    return code > 32 ? 0 : (code == 0 ? ERROR_OUTOFMEMORY : (uint32_t)code);
}

// Opens a file with its default application or a folder in Explorer.
uint32_t grif_open(const uint8_t *path, size_t len) {
    wchar_t *full = full_path(path, len);
    if (full == NULL) return ERROR_INVALID_NAME;
    uint32_t error = shell_open(full, NULL);
    free(full);
    return error;
}

// Opens the folder in Explorer with the file selected.
uint32_t grif_reveal(const uint8_t *path, size_t len) {
    wchar_t *full = full_path(path, len);
    if (full == NULL) return ERROR_INVALID_NAME;
    // A Windows file name cannot contain a quote, so quoting is enough.
    size_t size = wcslen(full) + 12;
    wchar_t *arguments = calloc(size, sizeof *arguments);
    uint32_t error = ERROR_OUTOFMEMORY;
    if (arguments != NULL) {
        wcscpy_s(arguments, size, L"/select,\"");
        wcscat_s(arguments, size, full);
        wcscat_s(arguments, size, L"\"");
        error = shell_open(L"explorer.exe", arguments);
    }
    free(arguments);
    free(full);
    return error;
}

// Runs `action` on the Shell item of `path` in the calling thread's single-threaded apartment.
static HRESULT with_item(const uint8_t *path, size_t len, HRESULT (*action)(IShellItem *, void *), void *context) {
    wchar_t *full = full_path(path, len);
    if (full == NULL) return HRESULT_FROM_WIN32(ERROR_INVALID_NAME);
    HRESULT hr = OleInitialize(NULL);
    if (SUCCEEDED(hr)) {
        IShellItem *item = NULL;
        hr = SHCreateItemFromParsingName(full, NULL, &IID_IShellItem, (void **)&item);
        if (SUCCEEDED(hr)) hr = action(item, context);
        RELEASE(item);
        OleUninitialize();
    }
    free(full);
    return hr;
}

static HRESULT recycle_item(IShellItem *item, void *context) {
    (void)context;
    IShellItem *parent = NULL, *bin = NULL, *moved = NULL;
    ITransferSource *source = NULL;
    HRESULT hr = item->lpVtbl->GetParent(item, &parent);
    if (SUCCEEDED(hr)) hr = parent->lpVtbl->BindToHandler(parent, NULL, &BHID_Transfer, &IID_ITransferSource, (void **)&source);
    if (SUCCEEDED(hr)) hr = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, NULL, &IID_IShellItem, (void **)&bin);
    if (SUCCEEDED(hr)) hr = source->lpVtbl->RecycleItem(source, item, bin, TSF_NORMAL, &moved);
    RELEASE(moved);
    RELEASE(source);
    RELEASE(bin);
    RELEASE(parent);
    return hr;
}

// Moves a file to the Recycle Bin, never deleting it when recycling is unavailable.
int32_t grif_recycle(const uint8_t *path, size_t len) {
    return with_item(path, len, recycle_item, NULL);
}

static FORMATETC file_drop(void) {
    return (FORMATETC){.cfFormat = CF_HDROP, .dwAspect = DVASPECT_CONTENT, .lindex = -1, .tymed = TYMED_HGLOBAL};
}

// The Shell's data object for the file. Requires a file list in global memory before a drag
// starts or the clipboard changes.
static HRESULT file_data(IShellItem *item, IDataObject **data) {
    HRESULT hr = item->lpVtbl->BindToHandler(item, NULL, &BHID_DataObject, &IID_IDataObject, (void **)data);
    if (FAILED(hr)) return hr;
    FORMATETC format = file_drop();
    hr = (*data)->lpVtbl->QueryGetData(*data, &format);
    if (hr == S_OK) return S_OK;
    RELEASE(*data);
    return FAILED(hr) ? hr : DV_E_FORMATETC;
}

static HRESULT copy_item(IShellItem *item, void *context) {
    (void)context;
    IDataObject *data = NULL;
    HRESULT hr = file_data(item, &data);
    if (SUCCEEDED(hr)) hr = OleSetClipboard(data);
    // Flush so paste works after the window or the process is gone.
    if (SUCCEEDED(hr)) hr = OleFlushClipboard();
    RELEASE(data);
    return hr;
}

// Puts the file itself on the clipboard.
int32_t grif_copy_file(const uint8_t *path, size_t len) {
    return with_item(path, len, copy_item, NULL);
}

static HRESULT drag_item(IShellItem *item, void *context) {
    (void)context;
    IDataObject *data = NULL;
    HRESULT hr = file_data(item, &data);
    if (SUCCEEDED(hr) && GetKeyState(VK_LBUTTON) < 0) {
        // Hand the window's pointer capture to OLE; Windows supplies the drop source and image.
        HWND source = GetCapture();
        (void)ReleaseCapture();
        DWORD effect = DROPEFFECT_NONE;
        hr = SHDoDragDrop(NULL, data, NULL, DROPEFFECT_COPY, &effect);
        // The drag loop took the release; without it the window would still see a held button.
        POINT at;
        if (source != NULL && GetCursorPos(&at) && ScreenToClient(source, &at)) {
            (void)PostMessageW(source, WM_LBUTTONUP, 0, MAKELPARAM(at.x, at.y));
        }
    }
    RELEASE(data);
    return hr;
}

// Runs the modal drag loop. Call on the window's thread while the left button is down;
// cancelling is a normal outcome.
int32_t grif_drag_file(const uint8_t *path, size_t len) {
    return with_item(path, len, drag_item, NULL);
}

typedef struct {
    uint8_t *out;
    size_t len;
    uint32_t *count, *written;
} Offer;

static HRESULT offer_item(IShellItem *item, void *context) {
    Offer *offer = context;
    IDataObject *data = NULL;
    HRESULT hr = file_data(item, &data);
    if (FAILED(hr)) return hr;
    FORMATETC format = file_drop();
    STGMEDIUM medium = {0};
    hr = data->lpVtbl->GetData(data, &format, &medium);
    if (SUCCEEDED(hr)) {
        HDROP drop = (HDROP)medium.hGlobal;
        *offer->count = DragQueryFileW(drop, UINT32_MAX, NULL, 0);
        UINT n = DragQueryFileW(drop, 0, NULL, 0);
        wchar_t *text = calloc((size_t)n + 1, sizeof *text);
        if (text != NULL && n > 0 && offer->len <= INT_MAX) {
            DragQueryFileW(drop, 0, text, n + 1);
            *offer->written = (uint32_t)WideCharToMultiByte(CP_UTF8, 0, text, (int)n, (char *)offer->out, (int)offer->len, NULL, NULL);
        }
        free(text);
        ReleaseStgMedium(&medium);
    }
    RELEASE(data);
    return hr;
}

// What a copy or drag would offer: the number of files and the first one's path. Lets tests
// check the data object without touching the clipboard.
int32_t grif_offered_file(const uint8_t *path, size_t path_len, uint8_t *out, size_t len, uint32_t *count, uint32_t *written) {
    *count = 0;
    *written = 0;
    Offer offer = {out, len, count, written};
    return with_item(path, path_len, offer_item, &offer);
}

// ---- Start with Windows ------------------------------------------------------------------

// The running executable's path as UTF-8; returns the bytes written, 0 on failure.
size_t grif_exe_path(uint8_t *out, size_t len) {
    static const DWORD CAP = 32768;
    wchar_t *path = calloc(CAP, sizeof *path);
    if (path == NULL || len > INT_MAX) {
        free(path);
        return 0;
    }
    DWORD n = GetModuleFileNameW(NULL, path, CAP);
    int written = n == 0 || n >= CAP ? 0 : WideCharToMultiByte(CP_UTF8, 0, path, (int)n, (char *)out, (int)len, NULL, NULL);
    free(path);
    return (size_t)written;
}

// The values below live under `key` of the current user: the `Run` key, or a test's own.
int32_t grif_run_exists(const uint8_t *key, size_t key_len, const uint8_t *name, size_t len) {
    wchar_t *at = wide(key, key_len), *value = wide(name, len);
    bool found = at != NULL && value != NULL &&
                 RegGetValueW(HKEY_CURRENT_USER, at, value, RRF_RT_ANY, NULL, NULL, NULL) == ERROR_SUCCESS;
    free(at);
    free(value);
    return found;
}

// Sets the `name` value to `command`. Returns 0 or a Win32 error.
uint32_t grif_run_set(const uint8_t *key, size_t key_len, const uint8_t *name, size_t name_len, const uint8_t *command, size_t command_len) {
    wchar_t *at = wide(key, key_len), *value = wide(name, name_len), *text = wide(command, command_len);
    LSTATUS status = ERROR_INVALID_PARAMETER;
    if (at != NULL && value != NULL && text != NULL) {
        status = RegSetKeyValueW(HKEY_CURRENT_USER, at, value, REG_SZ, text, (DWORD)((wcslen(text) + 1) * sizeof *text));
    }
    free(at);
    free(value);
    free(text);
    return (uint32_t)status;
}

// Deletes the `name` value; a missing value is fine. Returns 0 or a Win32 error.
uint32_t grif_run_delete(const uint8_t *key, size_t key_len, const uint8_t *name, size_t len) {
    wchar_t *at = wide(key, key_len), *value = wide(name, len);
    LSTATUS status = at == NULL || value == NULL ? ERROR_INVALID_PARAMETER : RegDeleteKeyValueW(HKEY_CURRENT_USER, at, value);
    free(at);
    free(value);
    return status == ERROR_FILE_NOT_FOUND ? 0 : (uint32_t)status;
}

// Removes the empty key a test made; a key that still holds values stays. Returns 0 or a Win32 error.
uint32_t grif_run_drop_empty(const uint8_t *key, size_t key_len) {
    wchar_t *at = wide(key, key_len);
    DWORD values = 0;
    LSTATUS status = ERROR_INVALID_PARAMETER;
    if (at != NULL) {
        HKEY open = NULL;
        status = RegOpenKeyExW(HKEY_CURRENT_USER, at, 0, KEY_READ, &open);
        if (status == ERROR_SUCCESS) {
            status = RegQueryInfoKeyW(open, NULL, NULL, NULL, NULL, NULL, NULL, &values, NULL, NULL, NULL, NULL);
            RegCloseKey(open);
        }
        if (status == ERROR_SUCCESS) status = values != 0 ? ERROR_DIR_NOT_EMPTY : RegDeleteKeyW(HKEY_CURRENT_USER, at);
    }
    free(at);
    return (uint32_t)status;
}

// ---- Tray icon, global shortcuts and overlays --------------------------------------------

// One hidden window on its own thread owns the notification icon and the hotkeys, because both
// are tied to the window's thread. The overlay windows live on that thread too. What happens there
// is queued for `grif_shell_next`.
// The window is top-level: message-only windows never get the `TaskbarCreated` broadcast.

enum { SHELL_ACTIVATE = 1, SHELL_MENU = 2, SHELL_HOTKEY = 3, SHELL_POINTER = 4, SHELL_KEY = 5, SHELL_NOTICE = 6, SHELL_LAUNCH = 7 };
enum { POINTER_MOVE = 0, POINTER_DOWN = 1, POINTER_UP = 2, POINTER_CANCEL = 3 };
enum { OVERLAY_FOCUS = 1, OVERLAY_CLICK_THROUGH = 2, OVERLAY_PRIVATE = 4 };
enum { MENU_ACTION = 0, MENU_DISABLED = 1, MENU_SEPARATOR = 2 };
enum { SHELL_ID_CAP = 64, SHELL_QUEUE = 64, SHELL_DATA = 5, OVERLAYS = 10 };
enum {
    SHELL_CALLBACK = WM_APP + 1,
    SHELL_TIP = WM_APP + 2,
    SHELL_REGISTER = WM_APP + 3,
    SHELL_UNREGISTER = WM_APP + 4,
    SHELL_STOP = WM_APP + 5,
    SHELL_OVERLAY_OPEN = WM_APP + 6,
    SHELL_OVERLAY_DRAW = WM_APP + 7,
    SHELL_OVERLAY_CLOSE = WM_APP + 8,
    SHELL_SHOW_NOTICE = WM_APP + 9,
    SHELL_LAUNCHED = WM_APP + 10,
};

typedef struct {
    uint32_t kind;
    uint8_t id[SHELL_ID_CAP];
    size_t id_len;
    wchar_t *label;
} MenuItem;

// Counted, so the menu on screen stays valid when a new one replaces it.
typedef struct {
    volatile LONG refs;
    size_t count, cap;
    MenuItem *items;
} Menu;

// `data` by kind: menu [id length]; hotkey [id]; pointer [overlay, phase, x, y, MOD_* flags];
// key [overlay, virtual key, MOD_* flags, 1 when repeated]; launch [1 when it asks to quit].
typedef struct {
    int32_t kind;
    int32_t data[SHELL_DATA];
    uint8_t id[SHELL_ID_CAP];
} ShellEvent;

typedef struct TrayShell TrayShell;

// One line of a drawing, in pixels of its window. Colors are straight 0xAARRGGBB.
enum { SHAPE_FILL = 0, SHAPE_REPLACE = 1, SHAPE_BORDER = 2, SHAPE_TEXT = 3, SHAPE_BUTTON = 4 };
typedef struct {
    int64_t kind, x, y, w, h;
    int64_t color;
    // Corner radius, border width or font height.
    int64_t size;
    // Text only: weight, 1 to center it, and its place in the text block. A button is not painted:
    // its text is its name for screen readers and its weight 1 while it is switched on.
    int64_t weight, centered, text, text_len;
} Shape;
enum { SHAPE_WORDS = 11, SHAPES_MAX = 256, OVERLAY_SIDE_MAX = 16384 };

// A per-pixel transparent window. Only its own thread touches it, except `cursor`.
typedef struct {
    TrayShell *shell;
    uint32_t slot;
    HWND window;
    RECT rect;
    uint32_t flags;
    volatile LONG cursor;
    HDC dc;
    HBITMAP bitmap;
    HGDIOBJ stock;
    uint32_t *pixels;
    bool pressed;
    Shape *shapes;
    size_t shape_count;
    uint8_t *text;
} Overlay;

struct TrayShell {
    HANDLE thread, ready;
    HWND window;
    HICON icon;
    UINT taskbar_created;
    DWORD error;
    volatile LONG shown;
    Overlay overlays[OVERLAYS];
    // Guards everything below.
    SRWLOCK lock;
    CONDITION_VARIABLE arrived;
    wchar_t tip[128];
    Menu *menu, *next;
    ShellEvent queue[SHELL_QUEUE];
    size_t head, queued;
    bool woken;
};

// Copies `text`, cut to `cap` units with the NUL and never inside a character.
static void copy_cut(wchar_t *out, size_t cap, const wchar_t *text) {
    size_t n = wcslen(text), max = cap - 1;
    if (n > max) n = IS_HIGH_SURROGATE(text[max - 1]) ? max - 1 : max;
    memset(out, 0, cap * sizeof *out);
    memcpy(out, text, n * sizeof *out);
}

static void menu_release(Menu *menu) {
    if (menu == NULL || InterlockedDecrement(&menu->refs) != 0) return;
    for (size_t i = 0; i < menu->count; i++) free(menu->items[i].label);
    free(menu->items);
    free(menu);
}

// Drops the event when nobody has read the last 64.
static void shell_push(TrayShell *s, const ShellEvent *event) {
    AcquireSRWLockExclusive(&s->lock);
    ShellEvent *last = s->queued == 0 ? NULL : &s->queue[(s->head + s->queued - 1) % SHELL_QUEUE];
    // Only the latest of successive pointer moves matters.
    if (last != NULL && last->kind == SHELL_POINTER && event->kind == SHELL_POINTER && last->data[1] == POINTER_MOVE &&
        event->data[1] == POINTER_MOVE && last->data[0] == event->data[0]) {
        *last = *event;
    } else if (s->queued < SHELL_QUEUE) {
        s->queue[(s->head + s->queued++) % SHELL_QUEUE] = *event;
    }
    ReleaseSRWLockExclusive(&s->lock);
    WakeConditionVariable(&s->arrived);
}

static void shell_notify(TrayShell *s, DWORD message) {
    if (s->icon == NULL) return;
    NOTIFYICONDATAW data = {.cbSize = sizeof data, .hWnd = s->window, .uID = 1};
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = SHELL_CALLBACK;
    data.hIcon = s->icon;
    AcquireSRWLockShared(&s->lock);
    memcpy(data.szTip, s->tip, sizeof s->tip);
    ReleaseSRWLockShared(&s->lock);
    BOOL ok = Shell_NotifyIconW(message, &data);
    // `TaskbarCreated` also comes when only the scale changed and the icon is still there.
    if (!ok && message == NIM_ADD) ok = Shell_NotifyIconW(NIM_MODIFY, &data);
    if (message == NIM_ADD) InterlockedExchange(&s->shown, ok != FALSE);
}

// Lets menus follow Windows' dark mode. uxtheme offers this by number only, the same numbers since
// Windows 10 1903 (build 18362); older builds have something else there and keep light menus.
static void follow_dark_menus(void) {
    typedef LONG(WINAPI * GetVersionFn)(OSVERSIONINFOW *);
    typedef int(WINAPI * SetAppModeFn)(int);
    typedef void(WINAPI * FlushMenusFn)(void);
    HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
    GetVersionFn get_version = ntdll != NULL ? (GetVersionFn)(void *)GetProcAddress(ntdll, "RtlGetVersion") : NULL;
    OSVERSIONINFOW version = {.dwOSVersionInfoSize = sizeof version};
    if (get_version == NULL || get_version(&version) != 0 || version.dwBuildNumber < 18362) return;
    HMODULE uxtheme = LoadLibraryExW(L"uxtheme.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (uxtheme == NULL) return;
    SetAppModeFn set_app_mode = (SetAppModeFn)(void *)GetProcAddress(uxtheme, MAKEINTRESOURCEA(135));
    FlushMenusFn flush_menus = (FlushMenusFn)(void *)GetProcAddress(uxtheme, MAKEINTRESOURCEA(136));
    if (set_app_mode != NULL && flush_menus != NULL) {
        set_app_mode(1); // Dark when Windows' apps are.
        flush_menus();
    }
    FreeLibrary(uxtheme);
}

// Shows the menu at the cursor and queues the picked item.
static void shell_popup(TrayShell *s) {
    AcquireSRWLockExclusive(&s->lock);
    Menu *menu = s->menu;
    if (menu != NULL) InterlockedIncrement(&menu->refs);
    ReleaseSRWLockExclusive(&s->lock);
    if (menu == NULL) return;
    HMENU popup = CreatePopupMenu();
    if (popup != NULL) {
        for (size_t i = 0; i < menu->count; i++) {
            const MenuItem *item = &menu->items[i];
            if (item->kind == MENU_SEPARATOR) AppendMenuW(popup, MF_SEPARATOR, 0, NULL);
            else AppendMenuW(popup, MF_STRING | (item->kind == MENU_DISABLED ? MF_GRAYED : 0), i + 1, item->label);
        }
        POINT at = {0, 0};
        (void)GetCursorPos(&at);
        follow_dark_menus();
        // Without the foreground, the menu doesn't close when the user clicks elsewhere.
        SetForegroundWindow(s->window);
        UINT flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        if (GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0) flags |= TPM_RIGHTALIGN;
        size_t picked = (size_t)TrackPopupMenu(popup, flags, at.x, at.y, 0, s->window, NULL);
        PostMessageW(s->window, WM_NULL, 0, 0);
        DestroyMenu(popup);
        if (picked >= 1 && picked <= menu->count) {
            ShellEvent event = {.kind = SHELL_MENU, .data = {(int32_t)menu->items[picked - 1].id_len}};
            memcpy(event.id, menu->items[picked - 1].id, SHELL_ID_CAP);
            shell_push(s, &event);
        }
    }
    menu_release(menu);
}

typedef struct {
    uint32_t slot, flags;
    int32_t x, y, w, h;
} OverlayOpen;

typedef struct {
    Overlay *overlay;
    const int64_t *words;
    size_t count;
    const uint8_t *text;
    size_t text_len;
} OverlayDrawing;

typedef struct {
    const wchar_t *title, *text;
    bool error;
} Notice;

static const wchar_t OVERLAY_CLASS[] = L"GrifOverlay";

// ---- Fonts -------------------------------------------------------------------------------

// Inter, as `scripts/make-fonts.py` cuts it (SIL Open Font License, assets/fonts/Inter-LICENSE.txt).
static const uint8_t INTER_REGULAR[] = {
#embed "../assets/fonts/inter-regular.ttf"
};
static const uint8_t INTER_MEDIUM[] = {
#embed "../assets/fonts/inter-medium.ttf"
};
static const uint8_t INTER_SEMIBOLD[] = {
#embed "../assets/fonts/inter-semibold.ttf"
};
static const struct {
    const uint8_t *data;
    DWORD size;
    const wchar_t *file, *family;
} INTER[] = {
    {INTER_REGULAR, sizeof INTER_REGULAR, L"inter-regular.ttf", L"Grif Inter regular"},
    {INTER_MEDIUM, sizeof INTER_MEDIUM, L"inter-medium.ttf", L"Grif Inter medium"},
    {INTER_SEMIBOLD, sizeof INTER_SEMIBOLD, L"inter-semibold.ttf", L"Grif Inter semibold"},
};

static bool file_holds(const wchar_t *path, const uint8_t *data, DWORD size) {
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) return false;
    LARGE_INTEGER length;
    uint8_t *found = malloc(size);
    DWORD got = 0;
    bool same = found != NULL && GetFileSizeEx(file, &length) && length.QuadPart == (LONGLONG)size &&
                ReadFile(file, found, size, &got, NULL) && got == size && memcmp(found, data, size) == 0;
    free(found);
    CloseHandle(file);
    return same;
}

// pkg/ui takes fonts from files only, so weight `index` of Inter goes to the folder for temporary
// files, unless it is there already. Returns the length of its UTF-8 path in `out`, or 0.
size_t grif_font_file(uint32_t index, uint8_t *out, size_t len) {
    wchar_t folder[MAX_PATH + 1], path[MAX_PATH + 64], fresh[MAX_PATH + 96];
    DWORD n = GetTempPathW(ARRAYSIZE(folder), folder);
    if (index >= ARRAYSIZE(INTER) || n == 0 || n >= ARRAYSIZE(folder) || len > INT_MAX) return 0;
    if (_snwprintf_s(path, ARRAYSIZE(path), _TRUNCATE, L"%lsGrif", folder) < 0) return 0;
    CreateDirectoryW(path, NULL);
    if (_snwprintf_s(path, ARRAYSIZE(path), _TRUNCATE, L"%lsGrif\\%ls", folder, INTER[index].file) < 0) return 0;
    if (!file_holds(path, INTER[index].data, INTER[index].size)) {
        // Never half a font under its final name.
        if (_snwprintf_s(fresh, ARRAYSIZE(fresh), _TRUNCATE, L"%ls.%lu", path, GetCurrentProcessId()) < 0) return 0;
        HANDLE file = CreateFileW(fresh, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
        if (file == INVALID_HANDLE_VALUE) return 0;
        DWORD wrote = 0;
        bool ok = WriteFile(file, INTER[index].data, INTER[index].size, &wrote, NULL) && wrote == INTER[index].size;
        CloseHandle(file);
        if (!ok || !MoveFileExW(fresh, path, MOVEFILE_REPLACE_EXISTING)) {
            DeleteFileW(fresh);
            return 0;
        }
    }
    int written = WideCharToMultiByte(CP_UTF8, 0, path, (int)wcslen(path), (char *)out, (int)len, NULL, NULL);
    return written > 0 ? (size_t)written : 0;
}

static BOOL CALLBACK load_inter(INIT_ONCE *once, void *param, void **context) {
    (void)once, (void)param, (void)context;
    for (size_t i = 0; i < ARRAYSIZE(INTER); i++) {
        DWORD count = 0;
        AddFontMemResourceEx((void *)(uintptr_t)INTER[i].data, INTER[i].size, NULL, &count);
    }
    return TRUE;
}

// GDI places letters on whole pixels, so overlays draw their text this much larger and shrink it.
#define TEXT_SCALE 4

// Fonts are few (two sizes per scale), so they are kept until the process ends.
static HFONT overlay_font(int height, int weight) {
    static INIT_ONCE loaded = INIT_ONCE_STATIC_INIT;
    InitOnceExecuteOnce(&loaded, load_inter, NULL, NULL);
    static SRWLOCK lock = SRWLOCK_INIT;
    static struct {
        int height, weight;
        HFONT font;
    } fonts[32];
    static size_t count = 0;
    HFONT font = NULL;
    AcquireSRWLockExclusive(&lock);
    for (size_t i = 0; i < count && font == NULL; i++) {
        if (fonts[i].height == height && fonts[i].weight == weight) font = fonts[i].font;
    }
    if (font == NULL && count < ARRAYSIZE(fonts)) {
        font = CreateFontW(-height * TEXT_SCALE, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS,
                           ANTIALIASED_QUALITY, DEFAULT_PITCH | FF_SWISS,
                           INTER[weight >= 600 ? 2 : weight >= 500 ? 1 : 0].family);
        if (font != NULL) {
            fonts[count].height = height;
            fonts[count].weight = weight;
            fonts[count++].font = font;
        }
    }
    ReleaseSRWLockExclusive(&lock);
    return font;
}

// Paints a straight color over a premultiplied pixel, `cover` of 255.
static inline void blend(uint32_t *at, uint32_t color, uint32_t cover) {
    uint32_t a = ((color >> 24) * cover + 127) / 255;
    if (a == 0) return;
    uint32_t r = ((color >> 16 & 255) * a + 127) / 255, g = ((color >> 8 & 255) * a + 127) / 255,
             b = ((color & 255) * a + 127) / 255;
    uint32_t under = *at, left = 255 - a;
    if (under != 0 && left != 0) {
        a += ((under >> 24) * left + 127) / 255;
        r += ((under >> 16 & 255) * left + 127) / 255;
        g += ((under >> 8 & 255) * left + 127) / 255;
        b += ((under & 255) * left + 127) / 255;
    }
    *at = a << 24 | r << 16 | g << 8 | b;
}

static void paint_rect(Overlay *o, RECT box, RECT clip, uint32_t color, bool replace) {
    RECT r;
    if (!IntersectRect(&r, &box, &clip)) return;
    size_t stride = (size_t)(o->rect.right - o->rect.left);
    // Over an untouched pixel the result is always the same.
    uint32_t plain = 0;
    blend(&plain, color, 255);
    for (LONG y = r.top; y < r.bottom; y++) {
        uint32_t *row = o->pixels + (size_t)y * stride;
        for (LONG x = r.left; x < r.right; x++) {
            if (replace || row[x] == 0) row[x] = plain;
            else blend(&row[x], color, 255);
        }
    }
}

static void paint_round(Overlay *o, RECT box, RECT clip, uint32_t color, float radius) {
    RECT r;
    if (!IntersectRect(&r, &box, &clip)) return;
    size_t stride = (size_t)(o->rect.right - o->rect.left);
    for (LONG y = r.top; y < r.bottom; y++) {
        uint32_t *row = o->pixels + (size_t)y * stride;
        float cy = (float)y + 0.5f, dy = fmaxf(fmaxf((float)box.top + radius - cy, cy - ((float)box.bottom - radius)), 0);
        for (LONG x = r.left; x < r.right; x++) {
            float cx = (float)x + 0.5f, dx = fmaxf(fmaxf((float)box.left + radius - cx, cx - ((float)box.right - radius)), 0);
            float cover = dx == 0 || dy == 0 ? 1 : fminf(fmaxf(radius + 0.5f - sqrtf(dx * dx + dy * dy), 0), 1);
            blend(&row[x], color, (uint32_t)(cover * 255 + 0.5f));
        }
    }
}

// GDI draws the text white on black in a larger scratch bitmap; its brightness is the coverage.
static void paint_text(Overlay *o, const Shape *s, RECT box, RECT clip) {
    RECT visible;
    HFONT font = overlay_font((int)s->size, (int)s->weight);
    wchar_t *text = wide(o->text + s->text, (size_t)s->text_len);
    if (font == NULL || text == NULL || !IntersectRect(&visible, &box, &clip)) {
        free(text);
        return;
    }
    int w = box.right - box.left, h = box.bottom - box.top, wide_w = w * TEXT_SCALE;
    BITMAPINFO info = {.bmiHeader = {.biSize = sizeof info.bmiHeader, .biWidth = wide_w, .biHeight = -h * TEXT_SCALE, .biPlanes = 1, .biBitCount = 32}};
    uint32_t *ink = NULL;
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, (void **)&ink, NULL, 0);
    if (dc != NULL && bitmap != NULL) {
        HGDIOBJ old_bitmap = SelectObject(dc, bitmap), old_font = SelectObject(dc, font);
        SetTextColor(dc, RGB(255, 255, 255));
        SetBkMode(dc, TRANSPARENT);
        RECT local = {0, 0, wide_w, h * TEXT_SCALE};
        DrawTextW(dc, text, -1, &local, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP | (s->centered ? DT_CENTER : DT_LEFT));
        GdiFlush();
        size_t stride = (size_t)(o->rect.right - o->rect.left);
        for (LONG y = visible.top; y < visible.bottom; y++) {
            for (LONG x = visible.left; x < visible.right; x++) {
                uint32_t sum = 0;
                for (int v = 0; v < TEXT_SCALE; v++) {
                    const uint32_t *line = ink + ((size_t)(y - box.top) * TEXT_SCALE + (size_t)v) * (size_t)wide_w + (size_t)(x - box.left) * TEXT_SCALE;
                    for (int u = 0; u < TEXT_SCALE; u++) sum += line[u] >> 8 & 255;
                }
                uint32_t cover = (sum + TEXT_SCALE * TEXT_SCALE / 2) / (TEXT_SCALE * TEXT_SCALE);
                if (cover != 0) blend(&o->pixels[(size_t)y * stride + (size_t)x], (uint32_t)s->color, cover);
            }
        }
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
    }
    if (bitmap != NULL) DeleteObject(bitmap);
    if (dc != NULL) DeleteDC(dc);
    free(text);
}

static RECT shape_box(const Shape *s) {
    return (RECT){(LONG)s->x, (LONG)s->y, (LONG)(s->x + s->w), (LONG)(s->y + s->h)};
}

static void paint_shape(Overlay *o, const Shape *s, RECT clip) {
    RECT box = shape_box(s);
    uint32_t color = (uint32_t)s->color;
    LONG size = (LONG)s->size;
    switch (s->kind) {
    case SHAPE_FILL:
        if (size > 0) paint_round(o, box, clip, color, fminf((float)size, (float)min(s->w, s->h) / 2));
        else paint_rect(o, box, clip, color, false);
        break;
    case SHAPE_REPLACE:
        paint_rect(o, box, clip, color, true);
        break;
    case SHAPE_BORDER: {
        LONG x = min(size, (box.right - box.left + 1) / 2), y = min(size, (box.bottom - box.top + 1) / 2);
        paint_rect(o, (RECT){box.left, box.top, box.right, box.top + y}, clip, color, true);
        paint_rect(o, (RECT){box.left, box.bottom - y, box.right, box.bottom}, clip, color, true);
        paint_rect(o, (RECT){box.left, box.top + y, box.left + x, box.bottom - y}, clip, color, true);
        paint_rect(o, (RECT){box.right - x, box.top + y, box.right, box.bottom - y}, clip, color, true);
        break;
    }
    case SHAPE_TEXT:
        paint_text(o, s, box, clip);
        break;
    default:
        break;
    }
}

static bool same_shape(const Shape *a, const uint8_t *a_text, const Shape *b, const uint8_t *b_text) {
    Shape moved = *a;
    moved.text = b->text;
    return memcmp(&moved, b, sizeof moved) == 0 &&
           (a->text_len == 0 || memcmp(a_text + a->text, b_text + b->text, (size_t)a->text_len) == 0);
}

// Overlays paint their own buttons, so screen readers get them from here: each line of text and
// each button of the current drawing is a child, numbered from 1. Calls arrive on the shell's
// thread, which owns the windows and their drawings.
typedef struct {
    IAccessible base;
    volatile LONG refs;
    HWND window;
} OverlayAccess;

static Overlay *access_overlay(IAccessible *self) {
    HWND window = ((OverlayAccess *)self)->window;
    Overlay *o = IsWindow(window) ? (Overlay *)GetWindowLongPtrW(window, GWLP_USERDATA) : NULL;
    return o != NULL && o->window == window ? o : NULL;
}

static bool access_item(const Overlay *o, const Shape *s) {
    if (s->kind == SHAPE_BUTTON) return true;
    if (s->kind != SHAPE_TEXT) return false;
    // The caption on a button is not a line of its own.
    for (size_t i = 0; i < o->shape_count; i++) {
        const Shape *b = &o->shapes[i];
        if (b->kind == SHAPE_BUTTON && b->x == s->x && b->y == s->y && b->w == s->w && b->h == s->h) return false;
    }
    return true;
}

static LONG access_count(const Overlay *o) {
    LONG n = 0;
    for (size_t i = 0; i < o->shape_count; i++) n += access_item(o, &o->shapes[i]);
    return n;
}

// The child `id` stands for; NULL with S_OK in `hr` is the window itself.
static const Shape *access_child(IAccessible *self, VARIANT id, Overlay **overlay, HRESULT *hr) {
    Overlay *o = *overlay = access_overlay(self);
    *hr = o == NULL ? CO_E_OBJNOTCONNECTED : id.vt != VT_I4 || id.lVal < 0 ? E_INVALIDARG : S_OK;
    if (FAILED(*hr) || id.lVal == CHILDID_SELF) return NULL;
    LONG n = 0;
    for (size_t i = 0; i < o->shape_count; i++) {
        if (access_item(o, &o->shapes[i]) && ++n == id.lVal) return &o->shapes[i];
    }
    *hr = E_INVALIDARG;
    return NULL;
}

static HRESULT STDMETHODCALLTYPE access_query(IAccessible *self, REFIID id, void **out) {
    if (out == NULL) return E_POINTER;
    *out = NULL;
    if (!IsEqualIID(id, &IID_IUnknown) && !IsEqualIID(id, &IID_IDispatch) && !IsEqualIID(id, &IID_IAccessible)) return E_NOINTERFACE;
    InterlockedIncrement(&((OverlayAccess *)self)->refs);
    *out = self;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE access_retain(IAccessible *self) {
    return (ULONG)InterlockedIncrement(&((OverlayAccess *)self)->refs);
}
static ULONG STDMETHODCALLTYPE access_release(IAccessible *self) {
    LONG left = InterlockedDecrement(&((OverlayAccess *)self)->refs);
    if (left == 0) free(self);
    return (ULONG)left;
}
static HRESULT STDMETHODCALLTYPE access_type_count(IAccessible *self, UINT *n) {
    (void)self;
    *n = 0;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE access_type(IAccessible *self, UINT i, LCID locale, ITypeInfo **out) {
    (void)self, (void)i, (void)locale;
    *out = NULL;
    return E_NOTIMPL;
}
static HRESULT STDMETHODCALLTYPE access_ids(IAccessible *self, REFIID id, LPOLESTR *names, UINT n, LCID locale, DISPID *out) {
    (void)self, (void)id, (void)names, (void)n, (void)locale, (void)out;
    return E_NOTIMPL;
}
static HRESULT STDMETHODCALLTYPE access_invoke(IAccessible *self, DISPID member, REFIID id, LCID locale, WORD flags, DISPPARAMS *in,
                                               VARIANT *out, EXCEPINFO *fault, UINT *bad) {
    (void)self, (void)member, (void)id, (void)locale, (void)flags, (void)in, (void)out, (void)fault, (void)bad;
    return E_NOTIMPL;
}
static HRESULT STDMETHODCALLTYPE access_parent(IAccessible *self, IDispatch **out) {
    *out = NULL;
    return AccessibleObjectFromWindow(((OverlayAccess *)self)->window, (DWORD)OBJID_WINDOW, &IID_IAccessible, (void **)out);
}
static HRESULT STDMETHODCALLTYPE access_children(IAccessible *self, LONG *n) {
    Overlay *o = access_overlay(self);
    *n = o == NULL ? 0 : access_count(o);
    return o == NULL ? CO_E_OBJNOTCONNECTED : S_OK;
}
static HRESULT STDMETHODCALLTYPE access_get_child(IAccessible *self, VARIANT id, IDispatch **out) {
    (void)self, (void)id;
    // Children are plain elements, reached through this object.
    *out = NULL;
    return S_FALSE;
}
static HRESULT STDMETHODCALLTYPE access_name(IAccessible *self, VARIANT id, BSTR *out) {
    Overlay *o;
    HRESULT hr;
    const Shape *s = access_child(self, id, &o, &hr);
    *out = NULL;
    if (FAILED(hr)) return hr;
    wchar_t *name = s == NULL ? NULL : wide(o->text + s->text, (size_t)s->text_len);
    *out = SysAllocString(s == NULL ? L"Grif" : name != NULL ? name : L"");
    free(name);
    return *out == NULL ? E_OUTOFMEMORY : S_OK;
}
// Value, description and keyboard shortcut: none.
static HRESULT STDMETHODCALLTYPE access_no_text(IAccessible *self, VARIANT id, BSTR *out) {
    (void)self, (void)id;
    *out = NULL;
    return DISP_E_MEMBERNOTFOUND;
}
static HRESULT STDMETHODCALLTYPE access_role(IAccessible *self, VARIANT id, VARIANT *out) {
    Overlay *o;
    HRESULT hr;
    const Shape *s = access_child(self, id, &o, &hr);
    VariantInit(out);
    if (FAILED(hr)) return hr;
    out->vt = VT_I4;
    out->lVal = s == NULL ? ROLE_SYSTEM_PANE : s->kind == SHAPE_BUTTON ? ROLE_SYSTEM_PUSHBUTTON : ROLE_SYSTEM_STATICTEXT;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE access_state(IAccessible *self, VARIANT id, VARIANT *out) {
    Overlay *o;
    HRESULT hr;
    const Shape *s = access_child(self, id, &o, &hr);
    VariantInit(out);
    if (FAILED(hr)) return hr;
    out->vt = VT_I4;
    if (s == NULL) out->lVal = (o->flags & OVERLAY_FOCUS) == 0 ? 0 : STATE_SYSTEM_FOCUSABLE | (GetFocus() == o->window ? STATE_SYSTEM_FOCUSED : 0);
    else out->lVal = s->kind != SHAPE_BUTTON ? STATE_SYSTEM_READONLY : s->weight != 0 ? STATE_SYSTEM_PRESSED : 0;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE access_help(IAccessible *self, BSTR *file, VARIANT id, LONG *topic) {
    (void)self, (void)id, (void)topic;
    *file = NULL;
    return DISP_E_MEMBERNOTFOUND;
}
static HRESULT STDMETHODCALLTYPE access_focus(IAccessible *self, VARIANT *out) {
    Overlay *o = access_overlay(self);
    VariantInit(out);
    if (o == NULL) return CO_E_OBJNOTCONNECTED;
    if (GetFocus() != o->window) return S_FALSE;
    out->vt = VT_I4;
    out->lVal = CHILDID_SELF;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE access_selection(IAccessible *self, VARIANT *out) {
    (void)self;
    VariantInit(out);
    return S_FALSE;
}
static HRESULT STDMETHODCALLTYPE access_action(IAccessible *self, VARIANT id, BSTR *out) {
    Overlay *o;
    HRESULT hr;
    const Shape *s = access_child(self, id, &o, &hr);
    *out = NULL;
    if (FAILED(hr)) return hr;
    if (s == NULL || s->kind != SHAPE_BUTTON) return DISP_E_MEMBERNOTFOUND;
    *out = SysAllocString(L"Press");
    return *out == NULL ? E_OUTOFMEMORY : S_OK;
}
static HRESULT STDMETHODCALLTYPE access_select(IAccessible *self, LONG flags, VARIANT id) {
    (void)self, (void)flags, (void)id;
    return DISP_E_MEMBERNOTFOUND;
}
static HRESULT STDMETHODCALLTYPE access_location(IAccessible *self, LONG *x, LONG *y, LONG *w, LONG *h, VARIANT id) {
    Overlay *o;
    HRESULT hr;
    const Shape *s = access_child(self, id, &o, &hr);
    *x = *y = *w = *h = 0;
    if (FAILED(hr)) return hr;
    *x = o->rect.left + (s == NULL ? 0 : (LONG)s->x);
    *y = o->rect.top + (s == NULL ? 0 : (LONG)s->y);
    *w = s == NULL ? o->rect.right - o->rect.left : (LONG)s->w;
    *h = s == NULL ? o->rect.bottom - o->rect.top : (LONG)s->h;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE access_navigate(IAccessible *self, LONG direction, VARIANT from, VARIANT *out) {
    Overlay *o;
    HRESULT hr;
    (void)access_child(self, from, &o, &hr);
    VariantInit(out);
    if (FAILED(hr)) return hr;
    LONG count = access_count(o), to = 0;
    if (from.lVal == CHILDID_SELF) to = direction == NAVDIR_FIRSTCHILD ? 1 : direction == NAVDIR_LASTCHILD ? count : 0;
    else to = direction == NAVDIR_NEXT ? from.lVal + 1 : direction == NAVDIR_PREVIOUS ? from.lVal - 1 : 0;
    if (to < 1 || to > count) return S_FALSE;
    out->vt = VT_I4;
    out->lVal = to;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE access_hit(IAccessible *self, LONG x, LONG y, VARIANT *out) {
    Overlay *o = access_overlay(self);
    VariantInit(out);
    if (o == NULL) return CO_E_OBJNOTCONNECTED;
    POINT p = {x, y};
    if (!PtInRect(&o->rect, p)) return S_FALSE;
    out->vt = VT_I4;
    out->lVal = CHILDID_SELF;
    p.x -= o->rect.left;
    p.y -= o->rect.top;
    LONG n = 0;
    for (size_t i = 0; i < o->shape_count; i++) {
        if (!access_item(o, &o->shapes[i])) continue;
        n++;
        RECT box = shape_box(&o->shapes[i]);
        if (PtInRect(&box, p)) out->lVal = n;
    }
    return S_OK;
}
// Pressing a button is a click in its middle, so it goes the same way.
static HRESULT STDMETHODCALLTYPE access_press(IAccessible *self, VARIANT id) {
    Overlay *o;
    HRESULT hr;
    const Shape *s = access_child(self, id, &o, &hr);
    if (FAILED(hr)) return hr;
    if (s == NULL || s->kind != SHAPE_BUTTON) return DISP_E_MEMBERNOTFOUND;
    LPARAM at = MAKELPARAM(s->x + s->w / 2, s->y + s->h / 2);
    return PostMessageW(o->window, WM_LBUTTONDOWN, MK_LBUTTON, at) && PostMessageW(o->window, WM_LBUTTONUP, 0, at) ? S_OK : E_FAIL;
}
static HRESULT STDMETHODCALLTYPE access_no_change(IAccessible *self, VARIANT id, BSTR text) {
    (void)self, (void)id, (void)text;
    return DISP_E_MEMBERNOTFOUND;
}

static IAccessibleVtbl overlay_access = {
    .QueryInterface = access_query,
    .AddRef = access_retain,
    .Release = access_release,
    .GetTypeInfoCount = access_type_count,
    .GetTypeInfo = access_type,
    .GetIDsOfNames = access_ids,
    .Invoke = access_invoke,
    .get_accParent = access_parent,
    .get_accChildCount = access_children,
    .get_accChild = access_get_child,
    .get_accName = access_name,
    .get_accValue = access_no_text,
    .get_accDescription = access_no_text,
    .get_accRole = access_role,
    .get_accState = access_state,
    .get_accHelp = access_no_text,
    .get_accHelpTopic = access_help,
    .get_accKeyboardShortcut = access_no_text,
    .get_accFocus = access_focus,
    .get_accSelection = access_selection,
    .get_accDefaultAction = access_action,
    .accSelect = access_select,
    .accLocation = access_location,
    .accNavigate = access_navigate,
    .accHitTest = access_hit,
    .accDoDefaultAction = access_press,
    .put_accName = access_no_change,
    .put_accValue = access_no_change,
};

static LRESULT overlay_describe(HWND window, WPARAM w) {
    OverlayAccess *access = calloc(1, sizeof *access);
    if (access == NULL) return 0;
    *access = (OverlayAccess){.base = {.lpVtbl = &overlay_access}, .refs = 1, .window = window};
    LRESULT answer = LresultFromObject(&IID_IAccessible, w, (IUnknown *)access);
    access_release(&access->base);
    return answer;
}

// Whether both drawings have the same buttons, by name and state.
static bool same_buttons(const Shape *a, size_t a_count, const uint8_t *a_text, const Shape *b, size_t b_count, const uint8_t *b_text) {
    size_t i = 0, j = 0;
    for (;; i++, j++) {
        while (i < a_count && a[i].kind != SHAPE_BUTTON) i++;
        while (j < b_count && b[j].kind != SHAPE_BUTTON) j++;
        if (i == a_count || j == b_count) return i == a_count && j == b_count;
        if (!same_shape(&a[i], a_text, &b[j], b_text)) return false;
    }
}

// Repaints and presents only what differs from the previous drawing. The first one shows the
// window.
static DWORD overlay_draw(const OverlayDrawing *d) {
    Overlay *o = d->overlay;
    if (o->window == NULL) return ERROR_INVALID_WINDOW_HANDLE;
    size_t count = d->count / SHAPE_WORDS;
    if (d->count % SHAPE_WORDS != 0 || count > SHAPES_MAX) return ERROR_INVALID_PARAMETER;
    Shape *shapes = calloc(count + 1, sizeof *shapes);
    uint8_t *text = malloc(d->text_len + 1);
    if (shapes == NULL || text == NULL) {
        free(shapes);
        free(text);
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    if (d->text_len != 0) memcpy(text, d->text, d->text_len);
    DWORD error = 0;
    for (size_t i = 0; i < count; i++) {
        const int64_t *w = d->words + i * SHAPE_WORDS;
        shapes[i] = (Shape){w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7], w[8], w[9], w[10]};
        const Shape *s = &shapes[i];
        const int64_t limit = 1 << 20;
        if (s->x < -limit || s->x > limit || s->y < -limit || s->y > limit || s->w < 0 || s->w > OVERLAY_SIDE_MAX || s->h < 0 ||
            s->h > OVERLAY_SIDE_MAX || s->size < 0 || s->size > 1000 || s->text < 0 || s->text_len < 0 ||
            (uint64_t)s->text + (uint64_t)s->text_len > d->text_len) {
            error = ERROR_INVALID_PARAMETER;
        }
    }
    if (error != 0) {
        free(shapes);
        free(text);
        return error;
    }
    SIZE size = {o->rect.right - o->rect.left, o->rect.bottom - o->rect.top};
    RECT all = {0, 0, size.cx, size.cy}, dirty = {0};
    bool first = o->shapes == NULL;
    if (first) dirty = all;
    for (size_t i = 0; !first && i < max(count, o->shape_count); i++) {
        bool old = i < o->shape_count, now = i < count;
        if (old && now && same_shape(&o->shapes[i], o->text, &shapes[i], text)) continue;
        RECT box;
        if (old && (box = shape_box(&o->shapes[i]), true)) UnionRect(&dirty, &dirty, &box);
        if (now && (box = shape_box(&shapes[i]), true)) UnionRect(&dirty, &dirty, &box);
    }
    bool renamed = !same_buttons(o->shapes, o->shape_count, o->text, shapes, count, text);
    free(o->shapes);
    free(o->text);
    o->shapes = shapes;
    o->shape_count = count;
    o->text = text;
    if (renamed && !first) NotifyWinEvent(EVENT_OBJECT_REORDER, o->window, OBJID_CLIENT, CHILDID_SELF);
    if (!IntersectRect(&dirty, &dirty, &all)) return 0;
    for (LONG y = dirty.top; y < dirty.bottom; y++) {
        memset(o->pixels + (size_t)y * (size_t)size.cx + dirty.left, 0, (size_t)(dirty.right - dirty.left) * 4);
    }
    for (size_t i = 0; i < count; i++) paint_shape(o, &shapes[i], dirty);
    POINT at = {o->rect.left, o->rect.top}, zero = {0, 0};
    BLENDFUNCTION mix = {AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
    UPDATELAYEREDWINDOWINFO info = {.cbSize = sizeof info, .pptDst = &at, .psize = &size, .hdcSrc = o->dc, .pptSrc = &zero,
                                    .pblend = &mix, .dwFlags = ULW_ALPHA, .prcDirty = first ? NULL : &dirty};
    if (!UpdateLayeredWindowIndirect(o->window, &info)) return GetLastError();
    if (first) {
        ShowWindow(o->window, (o->flags & OVERLAY_FOCUS) != 0 ? SW_SHOW : SW_SHOWNOACTIVATE);
        if ((o->flags & OVERLAY_FOCUS) != 0) {
            SetForegroundWindow(o->window);
            SetFocus(o->window);
        }
    }
    return 0;
}

static void overlay_close(Overlay *o) {
    HWND window = o->window;
    o->window = NULL;
    o->pressed = false;
    if (window != NULL) DestroyWindow(window);
    if (o->dc != NULL) {
        SelectObject(o->dc, o->stock);
        DeleteDC(o->dc);
    }
    if (o->bitmap != NULL) DeleteObject(o->bitmap);
    free(o->shapes);
    free(o->text);
    o->dc = NULL;
    o->bitmap = NULL;
    o->pixels = NULL;
    o->shapes = NULL;
    o->shape_count = 0;
    o->text = NULL;
}

// Creates the window hidden, replacing the one in that slot.
static DWORD overlay_open(TrayShell *s, const OverlayOpen *open) {
    Overlay *o = &s->overlays[open->slot];
    overlay_close(o);
    // Input still queued for the previous window must not reach this one.
    AcquireSRWLockExclusive(&s->lock);
    size_t kept = 0;
    for (size_t i = 0; i < s->queued; i++) {
        ShellEvent event = s->queue[(s->head + i) % SHELL_QUEUE];
        bool stale = (event.kind == SHELL_POINTER || event.kind == SHELL_KEY) && event.data[0] == (int32_t)open->slot;
        if (!stale) s->queue[(s->head + kept++) % SHELL_QUEUE] = event;
    }
    s->queued = kept;
    ReleaseSRWLockExclusive(&s->lock);
    o->shell = s;
    o->slot = open->slot;
    o->flags = open->flags;
    o->rect = (RECT){open->x, open->y, open->x + open->w, open->y + open->h};
    InterlockedExchange(&o->cursor, 0);
    BITMAPINFO info = {
        .bmiHeader = {.biSize = sizeof info.bmiHeader, .biWidth = open->w, .biHeight = -open->h, .biPlanes = 1, .biBitCount = 32}};
    DWORD style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    if ((open->flags & OVERLAY_FOCUS) == 0) style |= WS_EX_NOACTIVATE;
    if ((open->flags & OVERLAY_CLICK_THROUGH) != 0) style |= WS_EX_TRANSPARENT;
    o->dc = CreateCompatibleDC(NULL);
    if (o->dc != NULL) o->bitmap = CreateDIBSection(o->dc, &info, DIB_RGB_COLORS, (void **)&o->pixels, NULL, 0);
    if (o->bitmap != NULL) {
        o->stock = SelectObject(o->dc, o->bitmap);
        o->window = CreateWindowExW(style, OVERLAY_CLASS, L"Grif", WS_POPUP, open->x, open->y, open->w, open->h, NULL, NULL,
                                    GetModuleHandleW(NULL), o);
    }
    if (o->window == NULL) {
        DWORD error = GetLastError();
        overlay_close(o);
        return error != 0 ? error : ERROR_NOT_ENOUGH_MEMORY;
    }
    // Letters are commands here, not text to compose.
    ImmAssociateContext(o->window, NULL);
    if ((open->flags & OVERLAY_PRIVATE) != 0) SetWindowDisplayAffinity(o->window, WDA_EXCLUDEFROMCAPTURE);
    return 0;
}

static int32_t held_keys(void) {
    return (GetKeyState(VK_MENU) < 0 ? MOD_ALT : 0) | (GetKeyState(VK_CONTROL) < 0 ? MOD_CONTROL : 0) |
           (GetKeyState(VK_SHIFT) < 0 ? MOD_SHIFT : 0);
}

static LRESULT CALLBACK overlay_procedure(HWND window, UINT message, WPARAM w, LPARAM l) {
    if (message == WM_NCCREATE) {
        SetWindowLongPtrW(window, GWLP_USERDATA, (LONG_PTR)((const CREATESTRUCTW *)l)->lpCreateParams);
    }
    Overlay *o = (Overlay *)GetWindowLongPtrW(window, GWLP_USERDATA);
    // A window being replaced or closed no longer speaks for its slot.
    if (o == NULL || o->window != window) return DefWindowProcW(window, message, w, l);
    ShellEvent pointer = {.kind = SHELL_POINTER,
                          .data = {(int32_t)o->slot, POINTER_MOVE, (int16_t)LOWORD(l), (int16_t)HIWORD(l), held_keys()}};
    switch (message) {
    case WM_MOUSEMOVE:
        shell_push(o->shell, &pointer);
        return 0;
    case WM_LBUTTONDOWN:
        SetCapture(window);
        o->pressed = true;
        pointer.data[1] = POINTER_DOWN;
        shell_push(o->shell, &pointer);
        return 0;
    case WM_LBUTTONUP:
        if (!o->pressed) return 0;
        o->pressed = false;
        ReleaseCapture();
        pointer.data[1] = POINTER_UP;
        shell_push(o->shell, &pointer);
        return 0;
    case WM_CAPTURECHANGED:
        if (o->pressed) {
            o->pressed = false;
            pointer.data[1] = POINTER_CANCEL;
            shell_push(o->shell, &pointer);
        }
        return 0;
    case WM_KEYDOWN:
        shell_push(o->shell, &(ShellEvent){.kind = SHELL_KEY,
                                           .data = {(int32_t)o->slot, (int32_t)w, held_keys(), (l & (1 << 30)) != 0}});
        return 0;
    case WM_CLOSE:
        // Alt+F4 means Esc; the owner closes the window.
        shell_push(o->shell, &(ShellEvent){.kind = SHELL_KEY, .data = {(int32_t)o->slot, VK_ESCAPE}});
        return 0;
    case WM_GETOBJECT:
        if ((LONG)l == OBJID_CLIENT) return overlay_describe(window, w);
        break;
    case WM_MOUSEACTIVATE:
        if ((o->flags & OVERLAY_FOCUS) == 0) return MA_NOACTIVATE;
        break;
    case WM_SETCURSOR: {
        LONG cursor = InterlockedCompareExchange(&o->cursor, 0, 0);
        SetCursor(LoadCursorW(NULL, cursor == 1 ? IDC_CROSS : cursor == 2 ? IDC_HAND : cursor == 3 ? IDC_SIZEALL : IDC_ARROW));
        return TRUE;
    }
    default:
        break;
    }
    return DefWindowProcW(window, message, w, l);
}

// `w` is the hotkey id; `l` packs the MOD_* flags over the scan code.
static DWORD shell_register(HWND window, WPARAM w, LPARAM l) {
    // RegisterHotKey takes a virtual key: resolve the physical key in the current layout
    // rather than assuming US letters.
    UINT key = MapVirtualKeyW((UINT)(l & 0xffff), MAPVK_VSC_TO_VK_EX);
    if (key == 0) return ERROR_NOT_FOUND;
    return RegisterHotKey(window, (int)w, (UINT)(l >> 16) | MOD_NOREPEAT, key) ? 0 : GetLastError();
}

static const wchar_t SHELL_CLASS[] = L"GrifShell";
// The answer that tells a later launch it was heard.
enum { LAUNCH_HEARD = 0x47524946 };

static LRESULT CALLBACK shell_procedure(HWND window, UINT message, WPARAM w, LPARAM l) {
    if (message == WM_NCCREATE) {
        SetWindowLongPtrW(window, GWLP_USERDATA, (LONG_PTR)((const CREATESTRUCTW *)l)->lpCreateParams);
    }
    TrayShell *s = (TrayShell *)GetWindowLongPtrW(window, GWLP_USERDATA);
    if (s == NULL) return DefWindowProcW(window, message, w, l);
    if (message == s->taskbar_created) {
        // Explorer restarted, or started after Grif at sign-in.
        shell_notify(s, NIM_ADD);
        return 0;
    }
    switch (message) {
    case SHELL_CALLBACK:
        if (l == WM_LBUTTONUP) shell_push(s, &(ShellEvent){.kind = SHELL_ACTIVATE});
        if (l == WM_RBUTTONUP) shell_popup(s);
        if (l == NIN_BALLOONUSERCLICK) shell_push(s, &(ShellEvent){.kind = SHELL_NOTICE});
        return 0;
    case WM_HOTKEY:
        // Negative ids are the system's own snapshot keys.
        if ((int)w > 0) shell_push(s, &(ShellEvent){.kind = SHELL_HOTKEY, .data = {(int32_t)w}});
        return 0;
    case SHELL_TIP:
        shell_notify(s, NIM_MODIFY);
        return 0;
    case SHELL_REGISTER:
        return (LRESULT)shell_register(window, w, l);
    case SHELL_UNREGISTER:
        return UnregisterHotKey(window, (int)w) ? 0 : (LRESULT)GetLastError();
    case SHELL_OVERLAY_OPEN:
        return (LRESULT)overlay_open(s, (const OverlayOpen *)l);
    case SHELL_OVERLAY_DRAW:
        return (LRESULT)overlay_draw((const OverlayDrawing *)l);
    case SHELL_OVERLAY_CLOSE:
        overlay_close(&s->overlays[w]);
        return 0;
    case SHELL_SHOW_NOTICE: {
        const Notice *notice = (const Notice *)l;
        NOTIFYICONDATAW data = {.cbSize = sizeof data, .hWnd = window, .uID = 1, .uFlags = NIF_INFO};
        data.dwInfoFlags = notice->error ? NIIF_ERROR : NIIF_NONE;
        copy_cut(data.szInfoTitle, ARRAYSIZE(data.szInfoTitle), notice->title);
        copy_cut(data.szInfo, ARRAYSIZE(data.szInfo), notice->text);
        return s->icon != NULL && Shell_NotifyIconW(NIM_MODIFY, &data) ? 0 : ERROR_NOT_READY;
    }
    case SHELL_LAUNCHED:
        shell_push(s, &(ShellEvent){.kind = SHELL_LAUNCH, .data = {w != 0}});
        return LAUNCH_HEARD;
    case SHELL_STOP:
        for (size_t i = 0; i < OVERLAYS; i++) overlay_close(&s->overlays[i]);
        EndMenu();
        DestroyWindow(window);
        return 0;
    case WM_CLOSE:
        // Only SHELL_STOP ends the window; its owner still holds the handle.
        return 0;
    case WM_DESTROY: {
        NOTIFYICONDATAW data = {.cbSize = sizeof data, .hWnd = window, .uID = 1};
        if (s->icon != NULL) Shell_NotifyIconW(NIM_DELETE, &data);
        PostQuitMessage(0);
        return 0;
    }
    default:
        return DefWindowProcW(window, message, w, l);
    }
}

static DWORD WINAPI shell_thread(void *param) {
    TrayShell *s = param;
    // For the objects screen readers ask the overlays for.
    HRESULT com = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    HINSTANCE instance = GetModuleHandleW(NULL);
    WNDCLASSW class = {.lpfnWndProc = shell_procedure, .hInstance = instance, .lpszClassName = SHELL_CLASS};
    s->taskbar_created = RegisterWindowMessageW(L"TaskbarCreated");
    if (RegisterClassW(&class) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) {
        s->window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.lpszClassName, L"Grif", WS_POPUP, 0, 0, 0, 0,
                                    NULL, NULL, instance, s);
    }
    WNDCLASSW overlay = {.lpfnWndProc = overlay_procedure, .hInstance = instance, .lpszClassName = OVERLAY_CLASS};
    if (s->window != NULL && RegisterClassW(&overlay) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
        DWORD error = GetLastError();
        DestroyWindow(s->window);
        s->window = NULL;
        SetLastError(error);
    }
    if (s->window == NULL) {
        s->error = GetLastError();
        if (s->error == 0) s->error = ERROR_GEN_FAILURE;
        SetEvent(s->ready);
        if (SUCCEEDED(com)) CoUninitialize();
        return 0;
    }
    // Without a taskbar yet, `TaskbarCreated` adds the icon later.
    shell_notify(s, NIM_ADD);
    SetEvent(s->ready);
    MSG message;
    while (GetMessageW(&message, NULL, 0, 0) > 0) {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    if (SUCCEEDED(com)) CoUninitialize();
    return 0;
}

static HICON shell_icon(const uint8_t *rgba, size_t len, uint32_t size) {
    // The AND mask has word-aligned rows; Windows ignores it beside an alpha channel.
    uint8_t *bgra = malloc(len), *mask = calloc((size_t)size * ((size + 15) / 16), 2);
    HICON icon = NULL;
    if (bgra != NULL && mask != NULL) {
        for (size_t i = 0; i + 3 < len; i += 4) {
            bgra[i] = rgba[i + 2];
            bgra[i + 1] = rgba[i + 1];
            bgra[i + 2] = rgba[i];
            bgra[i + 3] = rgba[i + 3];
        }
        icon = CreateIcon(NULL, (int)size, (int)size, 1, 32, mask, bgra);
    }
    free(bgra);
    free(mask);
    return icon;
}

static bool shell_set_tip(TrayShell *s, const uint8_t *tip, size_t tip_len) {
    wchar_t *text = wide(tip, tip_len);
    if (text == NULL) return false;
    AcquireSRWLockExclusive(&s->lock);
    copy_cut(s->tip, ARRAYSIZE(s->tip), text);
    ReleaseSRWLockExclusive(&s->lock);
    free(text);
    return true;
}

static void shell_free(TrayShell *s) {
    if (s->thread != NULL) CloseHandle(s->thread);
    if (s->ready != NULL) CloseHandle(s->ready);
    if (s->icon != NULL) DestroyIcon(s->icon);
    menu_release(s->menu);
    menu_release(s->next);
    free(s);
}

// Starts the window and shows the icon: `size` x `size` straight RGBA, or an empty slice for
// shortcuts without an icon. Returns 0 or a Win32 error.
uint32_t grif_shell_start(const uint8_t *rgba, size_t rgba_len, uint32_t size, const uint8_t *tip, size_t tip_len,
                              uint64_t *handle) {
    *handle = 0;
    if (rgba_len != 0 && (size == 0 || size > 256 || rgba_len != (size_t)size * size * 4)) return ERROR_INVALID_PARAMETER;
    TrayShell *s = calloc(1, sizeof *s);
    if (s == NULL) return ERROR_NOT_ENOUGH_MEMORY;
    InitializeSRWLock(&s->lock);
    InitializeConditionVariable(&s->arrived);
    DWORD error = 0;
    if (!shell_set_tip(s, tip, tip_len)) error = ERROR_INVALID_PARAMETER;
    if (error == 0 && rgba_len != 0 && (s->icon = shell_icon(rgba, rgba_len, size)) == NULL) error = ERROR_NOT_ENOUGH_MEMORY;
    if (error == 0 && (s->ready = CreateEventW(NULL, TRUE, FALSE, NULL)) == NULL) error = GetLastError();
    if (error == 0 && (s->thread = CreateThread(NULL, 0, shell_thread, s, 0, NULL)) == NULL) error = GetLastError();
    if (error == 0) {
        WaitForSingleObject(s->ready, INFINITE);
        error = s->error;
        if (error != 0) WaitForSingleObject(s->thread, INFINITE);
    }
    if (error != 0) {
        shell_free(s);
        return error;
    }
    *handle = (uint64_t)(uintptr_t)s;
    return 0;
}

// Removes the icon, the menu and every hotkey. No other call may be using the handle.
void grif_shell_stop(uint64_t handle) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (s == NULL) return;
    PostMessageW(s->window, SHELL_STOP, 0, 0);
    WaitForSingleObject(s->thread, INFINITE);
    shell_free(s);
}

// Whether the taskbar accepted the icon.
int32_t grif_shell_shown(uint64_t handle) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    return InterlockedCompareExchange(&s->shown, 0, 0) != 0;
}

uint32_t grif_shell_tooltip(uint64_t handle, const uint8_t *tip, size_t tip_len) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (!shell_set_tip(s, tip, tip_len)) return ERROR_INVALID_PARAMETER;
    PostMessageW(s->window, SHELL_TIP, 0, 0);
    return 0;
}

// Adds an item to the menu being built: 0 action, 1 disabled, 2 separator.
uint32_t grif_shell_menu_add(uint64_t handle, uint32_t kind, const uint8_t *id, size_t id_len, const uint8_t *label,
                                 size_t label_len) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (id_len > SHELL_ID_CAP || kind > MENU_SEPARATOR) return ERROR_INVALID_PARAMETER;
    MenuItem item = {.kind = kind, .id_len = id_len, .label = wide(label, label_len)};
    if (item.label == NULL) return ERROR_INVALID_PARAMETER;
    if (id_len != 0) memcpy(item.id, id, id_len);
    AcquireSRWLockExclusive(&s->lock);
    if (s->next == NULL && (s->next = calloc(1, sizeof *s->next)) != NULL) s->next->refs = 1;
    Menu *menu = s->next;
    if (menu != NULL && menu->count == menu->cap) {
        size_t cap = menu->cap == 0 ? 16 : menu->cap * 2;
        MenuItem *items = realloc(menu->items, cap * sizeof *items);
        if (items != NULL) {
            menu->items = items;
            menu->cap = cap;
        }
    }
    bool ok = menu != NULL && menu->count < menu->cap;
    if (ok) menu->items[menu->count++] = item;
    ReleaseSRWLockExclusive(&s->lock);
    if (ok) return 0;
    free(item.label);
    return ERROR_NOT_ENOUGH_MEMORY;
}

// Ends the menu being built. `keep` makes it the menu of the next right click; 0 drops it.
void grif_shell_menu_end(uint64_t handle, uint32_t keep) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    AcquireSRWLockExclusive(&s->lock);
    Menu *old = s->next;
    if (keep != 0) {
        old = s->menu;
        s->menu = s->next;
    }
    s->next = NULL;
    ReleaseSRWLockExclusive(&s->lock);
    menu_release(old);
}

// Registers a hotkey under `id` (1 to 0xbfff): MOD_* flags and a set 1 scan code. Returns 0 or a
// Win32 error, ERROR_NOT_FOUND when the keyboard layout has no such key.
uint32_t grif_shell_register(uint64_t handle, uint32_t id, uint32_t mods, uint32_t scan) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (id == 0 || id > 0xbfff || mods > 0xf || scan > 0xffff) return ERROR_INVALID_PARAMETER;
    return (uint32_t)SendMessageW(s->window, SHELL_REGISTER, id, (LPARAM)((mods << 16) | scan));
}

uint32_t grif_shell_unregister(uint64_t handle, uint32_t id) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    return (uint32_t)SendMessageW(s->window, SHELL_UNREGISTER, id, 0);
}

// Waits for the next event: 0 none, 1 icon clicked, 2 menu item (`out` gets its id), 3 hotkey,
// 4 pointer, 5 key, 6 notice clicked, 7 another launch. `info` gets the five numbers `ShellEvent` describes.
int32_t grif_shell_next(uint64_t handle, uint32_t timeout_ms, uint8_t *out, size_t len, int32_t *info, size_t info_len) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (len < SHELL_ID_CAP || info_len < SHELL_DATA) return 0;
    ShellEvent event = {0};
    ULONGLONG deadline = GetTickCount64() + timeout_ms;
    AcquireSRWLockExclusive(&s->lock);
    while (s->queued == 0 && !s->woken) {
        ULONGLONG now = GetTickCount64();
        if (now >= deadline) break;
        SleepConditionVariableSRW(&s->arrived, &s->lock, (DWORD)(deadline - now), 0);
    }
    if (s->queued != 0) {
        event = s->queue[s->head];
        s->head = (s->head + 1) % SHELL_QUEUE;
        s->queued--;
    } else {
        s->woken = false;
    }
    ReleaseSRWLockExclusive(&s->lock);
    memcpy(info, event.data, sizeof event.data);
    memcpy(out, event.id, sizeof event.id);
    return event.kind;
}

// Makes the current or the next `grif_shell_next` return at once.
void grif_shell_wake(uint64_t handle) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    AcquireSRWLockExclusive(&s->lock);
    s->woken = true;
    ReleaseSRWLockExclusive(&s->lock);
    WakeConditionVariable(&s->arrived);
}

// Shows a notification from the tray icon. A click on it becomes event 6.
uint32_t grif_shell_notice(uint64_t handle, const uint8_t *title, size_t title_len, const uint8_t *text, size_t text_len,
                               uint32_t error) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    wchar_t *title_w = wide(title, title_len), *text_w = wide(text, text_len);
    Notice notice = {title_w, text_w, error != 0};
    uint32_t code = title_w == NULL || text_w == NULL
                        ? ERROR_INVALID_PARAMETER
                        : (uint32_t)SendMessageW(s->window, SHELL_SHOW_NOTICE, 0, (LPARAM)&notice);
    free(title_w);
    free(text_w);
    return code;
}

// Creates overlay `slot` at physical desktop pixels; the first drawing shows it. The selector has 0 and
// 3 to 9, one for each display; 1 and 2 are the recording outline and controls.
// `flags`: 1 takes the keyboard focus, 2 lets every click through, 4 stays out of recordings.
uint32_t grif_overlay_open(uint64_t handle, uint32_t slot, int32_t x, int32_t y, int32_t w, int32_t h, uint32_t flags) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (slot >= OVERLAYS || w <= 0 || h <= 0 || w > OVERLAY_SIDE_MAX || h > OVERLAY_SIDE_MAX) return ERROR_INVALID_PARAMETER;
    OverlayOpen open = {slot, flags, x, y, w, h};
    return (uint32_t)SendMessageW(s->window, SHELL_OVERLAY_OPEN, 0, (LPARAM)&open);
}

void grif_overlay_close(uint64_t handle, uint32_t slot) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (slot < OVERLAYS) SendMessageW(s->window, SHELL_OVERLAY_CLOSE, slot, 0);
}

// Replaces the drawing: 11 numbers per shape, as in `Shape`, and the text they point into.
uint32_t grif_overlay_draw(uint64_t handle, uint32_t slot, const int64_t *words, size_t count, const uint8_t *text,
                               size_t text_len) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (slot >= OVERLAYS) return ERROR_INVALID_PARAMETER;
    OverlayDrawing drawing = {&s->overlays[slot], words, count, text, text_len};
    return (uint32_t)SendMessageW(s->window, SHELL_OVERLAY_DRAW, 0, (LPARAM)&drawing);
}

// 0 arrow, 1 crosshair, 2 hand, 3 move; Windows asks for it at the next pointer move.
void grif_overlay_cursor(uint64_t handle, uint32_t slot, uint32_t cursor) {
    TrayShell *s = (TrayShell *)(uintptr_t)handle;
    if (slot < OVERLAYS) InterlockedExchange(&s->overlays[slot].cursor, (LONG)cursor);
}

// Width in pixels of one line of overlay text.
int32_t grif_text_width(const uint8_t *text, size_t len, uint32_t height, uint32_t weight) {
    wchar_t *line = wide(text, len);
    HDC dc = CreateCompatibleDC(NULL);
    HFONT font = height == 0 || height > 1000 || weight > 1000 ? NULL : overlay_font((int)height, (int)weight);
    RECT box = {0};
    if (line != NULL && dc != NULL && font != NULL) {
        HGDIOBJ old = SelectObject(dc, font);
        DrawTextW(dc, line, -1, &box, DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT);
        SelectObject(dc, old);
    }
    if (dc != NULL) DeleteDC(dc);
    free(line);
    return (box.right + TEXT_SCALE - 1) / TEXT_SCALE;
}

typedef struct {
    POINT point;
    HWND shell;
    RECT frame;
    bool found;
} WindowHit;

// Stops at the topmost window under the point that is not Grif's or the desktop.
static BOOL CALLBACK window_visit(HWND window, LPARAM l) {
    WindowHit *hit = (WindowHit *)l;
    RECT frame;
    DWORD process = 0, cloaked = 0;
    wchar_t class[64] = L"";
    if (window == hit->shell || !IsWindowVisible(window) || IsIconic(window) || !GetWindowRect(window, &frame) ||
        !PtInRect(&frame, hit->point) || GetWindowThreadProcessId(window, &process) == 0 || process == GetCurrentProcessId()) {
        return TRUE;
    }
    GetClassNameW(window, class, ARRAYSIZE(class));
    if (wcscmp(class, L"WorkerW") == 0 || wcscmp(class, L"Progman") == 0) return TRUE;
    // The extended frame leaves out the invisible resize border.
    if (FAILED(DwmGetWindowAttribute(window, DWMWA_CLOAKED, &cloaked, sizeof cloaked)) || cloaked != 0 ||
        FAILED(DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &frame, sizeof frame)) ||
        !PtInRect(&frame, hit->point)) {
        return TRUE;
    }
    hit->frame = frame;
    hit->found = true;
    return FALSE;
}

// Fills `[left, top, right, bottom]` of the window at a desktop point; 0 when there is none.
int32_t grif_window_at(int32_t x, int32_t y, int32_t *out, size_t len) {
    WindowHit hit = {.point = {x, y}, .shell = GetShellWindow()};
    if (len < 4) return 0;
    EnumWindows(window_visit, (LPARAM)&hit);
    if (!hit.found) return 0;
    out[0] = hit.frame.left;
    out[1] = hit.frame.top;
    out[2] = hit.frame.right;
    out[3] = hit.frame.bottom;
    return 1;
}

// Lets go of the console Windows opened for this process alone (started from Explorer).
void grif_drop_own_console(void) {
    DWORD ids[2];
    if (GetConsoleProcessList(ids, 2) == 1) FreeConsole();
}

// ---- One running copy ---------------------------------------------------------------------

// Makes this process the only Grif of the desktop session: 1 when it is. Otherwise the running
// one was told about this launch (`quit`: that it should end) and 0 comes back. A running copy
// that does not answer within five seconds is passed over. Call it once, from the main thread.
int32_t grif_claim_instance(uint32_t quit) {
    HANDLE only = CreateMutexW(NULL, FALSE, L"Local\\Grif-04A7CE51-5B33-4468-B1F8-CF891D0C272B");
    if (only == NULL) return 1;
    ULONGLONG deadline = GetTickCount64() + 5000;
    do {
        // The system releases it when the process ends.
        DWORD got = WaitForSingleObject(only, 50);
        if (got == WAIT_OBJECT_0 || got == WAIT_ABANDONED) return 1;
        HWND running = FindWindowW(SHELL_CLASS, NULL);
        DWORD process = 0;
        DWORD_PTR answer = 0;
        if (running == NULL) continue;
        GetWindowThreadProcessId(running, &process);
        AllowSetForegroundWindow(process);
        if (SendMessageTimeoutW(running, SHELL_LAUNCHED, quit, 0, SMTO_ABORTIFHUNG, 1000, &answer) != 0 && answer == LAUNCH_HEARD) {
            CloseHandle(only);
            return 0;
        }
    } while (GetTickCount64() < deadline);
    return 1;
}

// Starts a program without waiting for it. Returns 0 or a Win32 error.
uint32_t grif_run(const uint8_t *path, size_t path_len, const uint8_t *arguments, size_t arguments_len) {
    wchar_t *full = full_path(path, path_len), *rest = wide(arguments, arguments_len), *line = NULL;
    uint32_t error = ERROR_INVALID_NAME;
    if (full != NULL && rest != NULL) {
        size_t cap = wcslen(full) + wcslen(rest) + 4;
        line = calloc(cap, sizeof *line);
        error = ERROR_NOT_ENOUGH_MEMORY;
    }
    if (line != NULL) {
        line[0] = L'"';
        wcscat(line, full);
        wcscat(line, L"\" ");
        wcscat(line, rest);
        STARTUPINFOW start = {.cb = sizeof start};
        PROCESS_INFORMATION made = {0};
        error = CreateProcessW(full, line, NULL, NULL, FALSE, 0, NULL, NULL, &start, &made) ? 0 : GetLastError();
        if (error == 0) {
            CloseHandle(made.hThread);
            CloseHandle(made.hProcess);
        }
    }
    free(line);
    free(rest);
    free(full);
    return error;
}

// ---- Ordinary windows ---------------------------------------------------------------------

// pkg/ui creates and paints the result, settings and about windows; these calls add what it
// does not offer. All of them belong on the thread that opened the windows.

// Whether apps should be dark; dark when Windows does not say.
int32_t grif_dark_mode(void) {
    DWORD light = 0, size = sizeof light;
    RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", L"AppsUseLightTheme",
                 RRF_RT_REG_DWORD, NULL, &light, &size);
    return light == 0;
}

typedef struct {
    const wchar_t *title;
    HWND window;
} WindowSearch;

static BOOL CALLBACK window_match(HWND window, LPARAM l) {
    WindowSearch *search = (WindowSearch *)l;
    wchar_t text[256] = L"", class[64] = L"";
    GetClassNameW(window, class, ARRAYSIZE(class));
    GetWindowTextW(window, text, ARRAYSIZE(text));
    if (wcscmp(class, L"BloodUiWindowClass") != 0 || wcscmp(text, search->title) != 0) return TRUE;
    search->window = window;
    return FALSE;
}

static HWND own_window(const uint8_t *title, size_t len) {
    WindowSearch search = {.title = wide(title, len)};
    if (search.title != NULL) EnumThreadWindows(GetCurrentThreadId(), window_match, (LPARAM)&search);
    free((void *)search.title);
    return search.window;
}

// pkg/ui ignores WM_MOUSELEAVE, so whatever the pointer left stays highlighted. A move to a point
// outside says the same, except during a drag, which has moves of its own. That move asks for
// another WM_MOUSELEAVE, which goes no further.
static LRESULT CALLBACK leave_proc(HWND window, UINT message, WPARAM w, LPARAM l, UINT_PTR id, DWORD_PTR data) {
    static const wchar_t told[] = L"GrifPointerLeft";
    LRESULT result = DefSubclassProc(window, message, w, l);
    if (message == WM_MOUSELEAVE) {
        if (GetPropW(window, told) != NULL) RemovePropW(window, told);
        else if (GetKeyState(VK_LBUTTON) >= 0 && SetPropW(window, told, (HANDLE)1)) PostMessageW(window, WM_MOUSEMOVE, 0, MAKELPARAM(-1, -1));
    } else if (message == WM_MOUSEMOVE && l != MAKELPARAM(-1, -1)) {
        RemovePropW(window, told);
    } else if (message == WM_NCDESTROY) {
        RemovePropW(window, told);
        RemoveWindowSubclass(window, leave_proc, id);
    }
    (void)data;
    return result;
}

// Gives this thread's window `title` the icon (straight RGBA), a fixed `w` x `h` client area in
// logical pixels and a place on the monitor under the pointer. `corner`: at the bottom right,
// instead of centered. Returns 0 when there is no such window.
int32_t grif_dress(const uint8_t *title, size_t title_len, int32_t w, int32_t h, uint32_t corner, const uint8_t *rgba,
                       size_t rgba_len, uint32_t size) {
    // Shared by all windows, for as long as the process lives.
    static _Thread_local HICON icon;
    HWND window = own_window(title, title_len);
    if (window == NULL) return 0;
    SetWindowSubclass(window, leave_proc, 1, 0);
    if (icon == NULL && size != 0 && size <= 256 && rgba_len == (size_t)size * size * 4) icon = shell_icon(rgba, rgba_len, size);
    SendMessageW(window, WM_SETICON, ICON_SMALL, (LPARAM)icon);
    SendMessageW(window, WM_SETICON, ICON_BIG, (LPARAM)icon);
    SetWindowLongPtrW(window, GWL_STYLE, GetWindowLongPtrW(window, GWL_STYLE) & ~(LONG_PTR)(WS_THICKFRAME | WS_MAXIMIZEBOX));

    POINT pointer = {0};
    GetCursorPos(&pointer);
    MONITORINFO monitor = {.cbSize = sizeof monitor};
    if (!GetMonitorInfoW(MonitorFromPoint(pointer, MONITOR_DEFAULTTOPRIMARY), &monitor)) return 0;
    RECT area = monitor.rcWork;
    // The window takes the scale of the monitor it is on, so it goes there first.
    SetWindowPos(window, NULL, area.left, area.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    UINT dpi = GetDpiForWindow(window);
    RECT box = {0, 0, MulDiv(w, (int)dpi, 96), MulDiv(h, (int)dpi, 96)};
    AdjustWindowRectExForDpi(&box, (DWORD)GetWindowLongPtrW(window, GWL_STYLE), FALSE,
                             (DWORD)GetWindowLongPtrW(window, GWL_EXSTYLE), dpi);
    int outer_w = box.right - box.left, outer_h = box.bottom - box.top;
    int x = area.left + (area.right - area.left - outer_w) / 2, y = area.top + (area.bottom - area.top - outer_h) / 2;
    if (corner != 0) {
        // From the edges of the whole monitor, which leaves room for the taskbar.
        x = monitor.rcMonitor.right - MulDiv(24 + w, (int)dpi, 96);
        y = monitor.rcMonitor.bottom - MulDiv(80 + h, (int)dpi, 96);
    }
    if (x < area.left) x = area.left;
    if (y < area.top) y = area.top;
    SetWindowPos(window, NULL, x, y, outer_w, outer_h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    return 1;
}

static volatile LONG dialog_thread, dialogs_over;

static BOOL CALLBACK dialog_cancel(HWND window, LPARAM l) {
    (void)l;
    PostMessageW(window, WM_COMMAND, IDCANCEL, 0);
    return TRUE;
}

// Cancels the folder dialog on another thread, for good: no other one opens. Returns 1 while one
// is still there; a message over the dialog takes the first call for itself.
uint32_t grif_cancel_dialog(void) {
    InterlockedExchange(&dialogs_over, 1);
    DWORD thread = (DWORD)InterlockedCompareExchange(&dialog_thread, 0, 0);
    if (thread != 0) EnumThreadWindows(thread, dialog_cancel, 0);
    return thread != 0;
}

// Asks for a folder, starting at `from`, over the window in front when it is Grif's. Blocks until
// the dialog closes. Returns 1 with the UTF-8 path in `out`, 0 when cancelled, or an HRESULT.
int32_t grif_pick_folder(const uint8_t *title, size_t title_len, const uint8_t *from, size_t from_len, uint8_t *out,
                             size_t len, uint32_t *written) {
    *written = 0;
    HRESULT com = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    if (FAILED(com)) return com;
    wchar_t *heading = wide(title, title_len), *start = full_path(from, from_len), *path = NULL;
    IFileOpenDialog *dialog = NULL;
    IShellItem *folder = NULL, *picked = NULL;
    HWND owner = GetForegroundWindow();
    DWORD process = 0;
    GetWindowThreadProcessId(owner, &process);
    if (process != GetCurrentProcessId()) owner = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileOpenDialog, (void **)&dialog);
    FILEOPENDIALOGOPTIONS options = 0;
    if (SUCCEEDED(hr)) hr = IFileOpenDialog_GetOptions(dialog, &options);
    if (SUCCEEDED(hr)) hr = IFileOpenDialog_SetOptions(dialog, options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR);
    if (SUCCEEDED(hr) && heading != NULL) IFileOpenDialog_SetTitle(dialog, heading);
    // A folder that is gone leaves the choice of the start to Windows.
    if (SUCCEEDED(hr) && start != NULL && SUCCEEDED(SHCreateItemFromParsingName(start, NULL, &IID_IShellItem, (void **)&folder))) {
        IFileOpenDialog_SetFolder(dialog, folder);
    }
    if (SUCCEEDED(hr)) {
        InterlockedExchange(&dialog_thread, (LONG)GetCurrentThreadId());
        hr = InterlockedCompareExchange(&dialogs_over, 0, 0) != 0 ? HRESULT_FROM_WIN32(ERROR_CANCELLED)
                                                                  : IFileOpenDialog_Show(dialog, owner);
        InterlockedExchange(&dialog_thread, 0);
    }
    if (SUCCEEDED(hr)) hr = IFileOpenDialog_GetResult(dialog, &picked);
    if (SUCCEEDED(hr)) hr = IShellItem_GetDisplayName(picked, SIGDN_FILESYSPATH, &path);
    if (SUCCEEDED(hr)) {
        int n = len > INT_MAX ? 0 : WideCharToMultiByte(CP_UTF8, 0, path, (int)wcslen(path), (char *)out, (int)len, NULL, NULL);
        *written = (uint32_t)n;
        hr = n == 0 ? HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER) : S_OK;
    }
    CoTaskMemFree(path);
    if (picked != NULL) IShellItem_Release(picked);
    if (folder != NULL) IShellItem_Release(folder);
    if (dialog != NULL) IFileOpenDialog_Release(dialog);
    free(start);
    free(heading);
    CoUninitialize();
    if (hr == HRESULT_FROM_WIN32(ERROR_CANCELLED)) return 0;
    return SUCCEEDED(hr) ? 1 : hr;
}

// Restores this thread's window `title` and gives it the keyboard, as far as Windows allows. The
// window has to be on screen: of a hidden one Windows keeps `above`, always on top, as a note only,
// and then takes the same request for done. Asking for the opposite first clears that.
void grif_front(const uint8_t *title, size_t len, uint32_t above) {
    HWND window = own_window(title, len);
    if (window == NULL) return;
    if (IsIconic(window)) ShowWindow(window, SW_RESTORE);
    if (above != 0 && (GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOPMOST) == 0) {
        SetWindowPos(window, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    if (!SetForegroundWindow(window) && above == 0) {
        // Windows may keep the keyboard with the active program. The window still has to be seen: going
        // through always-on-top and back leaves it above the other ordinary windows.
        SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetWindowPos(window, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    BringWindowToTop(window);
}

// The shortcut recorder: while it watches, the keys of this thread's windows come here instead.
enum { RECORDED_KEYS = 16 };
static _Thread_local HHOOK key_hook;
static _Thread_local struct {
    uint32_t mods, scan;
} recorded[RECORDED_KEYS];
static _Thread_local uint32_t recorded_count;

static LRESULT CALLBACK key_seen(int code, WPARAM key, LPARAM l) {
    if (code != HC_ACTION) return CallNextHookEx(NULL, code, key, l);
    bool up = (l & 0x80000000) != 0, repeated = !up && (l & 0x40000000) != 0;
    uint32_t mods = 0, scan = ((uint32_t)l >> 16) & 0xff;
    if ((l & 0x01000000) != 0) scan |= 0xe000;
    // Keys made by other programs may come without a scan code.
    if ((scan & 0xff) == 0) scan = MapVirtualKeyW((UINT)key, MAPVK_VK_TO_VSC_EX);
    if (GetKeyState(VK_MENU) < 0) mods |= MOD_ALT;
    if (GetKeyState(VK_CONTROL) < 0) mods |= MOD_CONTROL;
    if (GetKeyState(VK_SHIFT) < 0) mods |= MOD_SHIFT;
    if (GetKeyState(VK_LWIN) < 0 || GetKeyState(VK_RWIN) < 0) mods |= MOD_WIN;
    uint32_t own = key == VK_MENU ? MOD_ALT : key == VK_CONTROL ? MOD_CONTROL : key == VK_SHIFT ? MOD_SHIFT
                 : key == VK_LWIN || key == VK_RWIN ? MOD_WIN : 0;
    // The state may not count this very key yet.
    mods = up ? mods & ~own : mods | own;
    bool modifier = own != 0;
    if (!repeated && (modifier || !up) && recorded_count < RECORDED_KEYS) {
        recorded[recorded_count].mods = mods;
        recorded[recorded_count++].scan = modifier ? 0 : scan;
    }
    return 1;
}

// Starts or stops the recorder. Returns 0 or a Win32 error.
uint32_t grif_keys_watch(uint32_t on) {
    if (key_hook != NULL && on == 0) {
        UnhookWindowsHookEx(key_hook);
        key_hook = NULL;
    }
    recorded_count = 0;
    if (key_hook == NULL && on != 0) {
        key_hook = SetWindowsHookExW(WH_KEYBOARD, key_seen, NULL, GetCurrentThreadId());
        if (key_hook == NULL) return GetLastError();
    }
    return 0;
}

// The next key: fills `[MOD_* flags held, scan code]`, the code 0 when only the modifiers changed.
// 1 when there is one, 0 for none, -1 when none of this thread's windows has the keyboard.
int32_t grif_keys_next(uint32_t *out, size_t len) {
    if (len < 2) return 0;
    if (recorded_count == 0) return key_hook != NULL && GetFocus() == NULL ? -1 : 0;
    out[0] = recorded[0].mods;
    out[1] = recorded[0].scan;
    recorded_count--;
    memmove(recorded, recorded + 1, recorded_count * sizeof recorded[0]);
    return 1;
}

// The environment variable `name` as UTF-8: returns the bytes written, 0 when it is empty, -1 when
// it is not set or does not fit.
int64_t grif_env(const uint8_t *name, size_t name_len, uint8_t *out, size_t len) {
    wchar_t *key = wide(name, name_len);
    wchar_t *value = calloc(32768, sizeof *value);
    int64_t written = -1;
    if (key != NULL && value != NULL && len <= INT_MAX) {
        SetLastError(ERROR_SUCCESS);
        DWORD n = GetEnvironmentVariableW(key, value, 32768);
        if (n == 0 && GetLastError() == ERROR_SUCCESS) written = 0;
        if (n != 0 && n < 32768) {
            int bytes = WideCharToMultiByte(CP_UTF8, 0, value, (int)n, (char *)out, (int)len, NULL, NULL);
            if (bytes > 0) written = bytes;
        }
    }
    free(value);
    free(key);
    return written;
}

// Writes a line of UTF-8 to the error output, if there is one.
void grif_log(const uint8_t *text, size_t len) {
    HANDLE out = GetStdHandle(STD_ERROR_HANDLE);
    DWORD written = 0;
    char *line = out == NULL || out == INVALID_HANDLE_VALUE || len >= MAXDWORD ? NULL : malloc(len + 1);
    if (line == NULL) return;
    // One write, so lines of different threads do not mix.
    memcpy(line, text, len);
    line[len] = '\n';
    WriteFile(out, line, (DWORD)len + 1, &written, NULL);
    free(line);
}

// ---- Input for the demo effects ----------------------------------------------------------

// Observes a recording, never changes input. Only presses, wheel turns and Ctrl+C, V or Z with
// the pointer inside the area are kept; everything else is dropped where Windows reports it.

enum { WATCH_CLICKS = 1, WATCH_WHEEL = 2, WATCH_SHORTCUTS = 4 };
enum { INPUT_LEFT = 1, INPUT_RIGHT = 2, INPUT_WHEEL_V = 3, INPUT_WHEEL_H = 4, INPUT_SHORTCUT = 5 };
enum { INPUT_QUEUE = 16, INPUT_DATA = 4, SHORTCUT_POLL_MS = 15 };

typedef struct {
    HANDLE thread, ready, stop;
    RECT area;
    uint32_t flags;
    DWORD error;
    SRWLOCK lock;
    // Kind, x and y in the area, then a wheel delta or a virtual key.
    int32_t queue[INPUT_QUEUE][INPUT_DATA];
    size_t head, queued;
} InputWatch;

// The hook callback has no parameter of its own; it runs on the thread that installed it.
static _Thread_local InputWatch *watching;

static void input_push(InputWatch *i, int32_t kind, POINT at, int32_t value) {
    AcquireSRWLockExclusive(&i->lock);
    if (i->queued < INPUT_QUEUE) {
        int32_t *slot = i->queue[(i->head + i->queued++) % INPUT_QUEUE];
        slot[0] = kind;
        slot[1] = at.x - i->area.left;
        slot[2] = at.y - i->area.top;
        slot[3] = value;
    }
    ReleaseSRWLockExclusive(&i->lock);
}

static LRESULT CALLBACK input_mouse(int code, WPARAM w, LPARAM l) {
    InputWatch *i = watching;
    if (code == HC_ACTION && i != NULL) {
        const MSLLHOOKSTRUCT *mouse = (const MSLLHOOKSTRUCT *)l;
        bool click = w == WM_LBUTTONDOWN || w == WM_RBUTTONDOWN, wheel = w == WM_MOUSEWHEEL || w == WM_MOUSEHWHEEL;
        bool wanted = (click && (i->flags & WATCH_CLICKS) != 0) || (wheel && (i->flags & WATCH_WHEEL) != 0);
        if (wanted && PtInRect(&i->area, mouse->pt)) {
            int32_t delta = wheel ? (int16_t)HIWORD(mouse->mouseData) : 0;
            int32_t kind = w == WM_LBUTTONDOWN   ? INPUT_LEFT
                           : w == WM_RBUTTONDOWN ? INPUT_RIGHT
                           : w == WM_MOUSEWHEEL  ? INPUT_WHEEL_V
                                                 : INPUT_WHEEL_H;
            if (click || delta != 0) input_push(i, kind, mouse->pt, delta);
        }
    }
    return CallNextHookEx(NULL, code, w, l);
}

static bool held(int key) {
    // Only the high bit means held now.
    return GetAsyncKeyState(key) < 0;
}

// The key of the shortcut being held, 0 for none, or -1 when the pointer is not over both the
// area and the active window. Without Ctrl no letter is ever asked for.
static int32_t input_shortcut(const InputWatch *i, POINT *at) {
    RECT active;
    HWND window = GetForegroundWindow();
    // Not the window under the pointer: that can be the recording frame.
    if (!GetCursorPos(at) || !PtInRect(&i->area, *at) || window == NULL || !GetWindowRect(window, &active) ||
        !PtInRect(&active, *at)) {
        return -1;
    }
    if (!held(VK_CONTROL) || held(VK_MENU) || held(VK_SHIFT) || held(VK_LWIN) || held(VK_RWIN)) return 0;
    bool c = held('C'), v = held('V'), z = held('Z');
    if (c + v + z != 1) return 0;
    return c ? 'C' : v ? 'V' : 'Z';
}

static DWORD WINAPI input_thread(void *param) {
    InputWatch *i = param;
    HHOOK hook = NULL;
    if ((i->flags & (WATCH_CLICKS | WATCH_WHEEL)) != 0) {
        watching = i;
        // All mouse input waits for this thread, so an encoder must not hold it up.
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        hook = SetWindowsHookExW(WH_MOUSE_LL, input_mouse, GetModuleHandleW(NULL), 0);
        if (hook == NULL) {
            i->error = GetLastError();
            if (i->error == 0) i->error = ERROR_GEN_FAILURE;
        }
    }
    bool ok = i->error == 0, shortcuts = (i->flags & WATCH_SHORTCUTS) != 0;
    SetEvent(i->ready);
    // Starts unknown, so a shortcut already held on entry is not shown.
    int32_t previous = -1;
    ULONGLONG next = 0;
    while (ok) {
        DWORD woke = MsgWaitForMultipleObjectsEx(1, &i->stop, shortcuts ? SHORTCUT_POLL_MS : INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        if (woke == WAIT_OBJECT_0 || woke == WAIT_FAILED) break;
        // Windows calls the hook from in here.
        MSG message;
        while (PeekMessageW(&message, NULL, 0, 0, PM_REMOVE)) {}
        if (shortcuts && GetTickCount64() >= next) {
            next = GetTickCount64() + SHORTCUT_POLL_MS;
            POINT at;
            int32_t key = input_shortcut(i, &at);
            if (key > 0 && previous >= 0 && key != previous) input_push(i, INPUT_SHORTCUT, at, key);
            previous = key;
        }
    }
    if (hook != NULL) UnhookWindowsHookEx(hook);
    return 0;
}

void grif_input_stop(uint64_t handle) {
    InputWatch *i = (InputWatch *)(uintptr_t)handle;
    if (i == NULL) return;
    if (i->thread != NULL) {
        SetEvent(i->stop);
        WaitForSingleObject(i->thread, INFINITE);
        CloseHandle(i->thread);
    }
    if (i->ready != NULL) CloseHandle(i->ready);
    if (i->stop != NULL) CloseHandle(i->stop);
    free(i);
}

// Observes the desktop area `x, y, w, h` for the WATCH_* flags. Returns 0 or a Win32 error.
uint32_t grif_input_start(int32_t x, int32_t y, int32_t w, int32_t h, uint32_t flags, uint64_t *out) {
    *out = 0;
    InputWatch *i = calloc(1, sizeof *i);
    if (i == NULL) return ERROR_NOT_ENOUGH_MEMORY;
    i->area = (RECT){x, y, x + w, y + h};
    i->flags = flags;
    i->ready = CreateEventW(NULL, TRUE, FALSE, NULL);
    i->stop = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (i->ready != NULL && i->stop != NULL) i->thread = CreateThread(NULL, 0, input_thread, i, 0, NULL);
    DWORD error = i->thread == NULL ? GetLastError() : 0;
    if (i->thread != NULL) {
        WaitForSingleObject(i->ready, INFINITE);
        error = i->error;
    } else if (error == 0) {
        error = ERROR_GEN_FAILURE;
    }
    if (error != 0) {
        grif_input_stop((uint64_t)(uintptr_t)i);
        return error;
    }
    *out = (uint64_t)(uintptr_t)i;
    return 0;
}

// Takes the oldest event as `[kind, x, y, value]`; 0 when there is none. Never waits.
int32_t grif_input_next(uint64_t handle, int32_t *out, size_t len) {
    InputWatch *i = (InputWatch *)(uintptr_t)handle;
    if (i == NULL || len < INPUT_DATA) return 0;
    AcquireSRWLockExclusive(&i->lock);
    bool any = i->queued > 0;
    if (any) {
        memcpy(out, i->queue[i->head], sizeof i->queue[0]);
        i->head = (i->head + 1) % INPUT_QUEUE;
        i->queued--;
    }
    ReleaseSRWLockExclusive(&i->lock);
    return any;
}
