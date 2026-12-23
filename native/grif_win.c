// Windows services for the Blood port, behind a small C ABI (`src/win.blood` declares it).
//
// Everything policy-related (timing, masks, queues, limits) lives in Blood. This file only
// wraps what needs COM/WinRT or Win32 structs: monitors, Windows Graphics Capture, WinHTTP,
// Shell file actions and the sign-in registry value. Slices arrive as `(pointer, size_t)`; handles cross the boundary as `uint64_t`.
#include <initguid.h>
#include <windows.h>
#include <d3d11.h>
#include <dxgi.h>
#include <ole2.h>
#include <roapi.h>
#include <shellapi.h>
#include <shellscalingapi.h>
#include <shlguid.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <winhttp.h>
#include <winstring.h>
#include <windows.graphics.capture.h>

// ---- Desktop -----------------------------------------------------------------------------

void grif_win_enable_dpi_awareness(void) {
    // Fails when already set, which is fine.
    (void)SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
}

int64_t grif_win_monitor_at(int32_t x, int32_t y) {
    POINT p = {x, y};
    return (int64_t)(intptr_t)MonitorFromPoint(p, MONITOR_DEFAULTTONULL);
}

// Fills `[left, top, width, height, dpi]`; 0 when the monitor no longer exists.
int32_t grif_win_monitor_geometry(int64_t monitor, int32_t *out, size_t len) {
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

// Fills `[x, y]` in global physical pixels.
void grif_win_cursor(int32_t *out, size_t len) {
    POINT p = {0, 0};
    (void)GetCursorPos(&p);
    if (len >= 2) {
        out[0] = p.x;
        out[1] = p.y;
    }
}

// Fills `[year, month, day, hour, minute, second]`.
void grif_win_local_time(uint16_t *out, size_t len) {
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
int64_t grif_win_ticks(void) {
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

void grif_win_capture_stop(uint64_t handle) {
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

static HRESULT create_device(Capture *c) {
    const D3D_DRIVER_TYPE kinds[] = {D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
    HRESULT hr = E_FAIL;
    for (int i = 0; i < 2 && c->device == NULL; i++) {
        hr = D3D11CreateDevice(NULL, kinds[i], NULL, D3D11_CREATE_DEVICE_BGRA_SUPPORT, NULL, 0, D3D11_SDK_VERSION,
                               &c->device, NULL, &c->context);
    }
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

    __x_ABI_CWindows_CGraphics_CSizeInt32 size;
    hr = c->item->lpVtbl->get_Size(c->item, &size);
    if (FAILED(hr)) return hr;
    if ((uint64_t)c->x + c->w > (uint64_t)size.Width || (uint64_t)c->y + c->h > (uint64_t)size.Height) return E_BOUNDS;

    PoolStatics *statics = NULL;
    hr = activation_factory(RuntimeClass_Windows_Graphics_Capture_Direct3D11CaptureFramePool, &ID_PoolStatics, (void **)&statics);
    if (SUCCEEDED(hr)) {
        hr = statics->lpVtbl->CreateFreeThreaded(statics, c->winrt_device, (int)DXGI_FORMAT_R8G8B8A8_UNORM, 2, size, &c->pool);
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

// Starts capturing the `w` x `h` crop at `x, y` of a monitor. Returns an HRESULT; on success
// `*out` is a handle for `grif_win_capture_next` and `grif_win_capture_stop`.
int32_t grif_win_capture_start(int64_t monitor, uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint32_t cursor, uint64_t *out) {
    *out = 0;
    if (w == 0 || h == 0) return E_INVALIDARG;
    // Keeps the multithreaded apartment alive for every thread that touches the capture.
    static volatile LONG mta = 0;
    if (InterlockedCompareExchange(&mta, 1, 0) == 0) {
        CO_MTA_USAGE_COOKIE cookie;
        HRESULT hr = CoIncrementMTAUsage(&cookie);
        if (FAILED(hr)) {
            InterlockedExchange(&mta, 0);
            return hr;
        }
    }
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
        grif_win_capture_stop((uint64_t)(uintptr_t)c);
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
    if ((uint64_t)c->x + c->w > (uint64_t)size.Width || (uint64_t)c->y + c->h > (uint64_t)size.Height) return NEXT_RESIZED;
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
int32_t grif_win_capture_next(uint64_t handle, uint32_t timeout_ms, uint8_t *out, size_t len, int64_t *ticks) {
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

void grif_win_http_close(uint64_t handle) {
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
uint32_t grif_win_http_get(const uint8_t *host, size_t host_len, uint16_t port, const uint8_t *path, size_t path_len,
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
        grif_win_http_close((uint64_t)(uintptr_t)http);
        return error;
    }
    DWORD value = 0;
    if (http_number(http->request, WINHTTP_QUERY_STATUS_CODE, &value)) *status = value;
    if (http_number(http->request, WINHTTP_QUERY_CONTENT_LENGTH, &value)) *length = value;
    *out = (uint64_t)(uintptr_t)http;
    return 0;
}

// Reads body bytes; `*read` is 0 at the end. Returns 0 or a Win32 error.
uint32_t grif_win_http_read(uint64_t handle, uint8_t *out, size_t len, uint32_t *read) {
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
size_t grif_win_error_text(uint32_t code, uint8_t *out, size_t len) {
    wchar_t text[512];
    DWORD n = FormatMessageW(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, NULL, code, 0, text, 512, NULL);
    while (n > 0 && (text[n - 1] == L'\r' || text[n - 1] == L'\n' || text[n - 1] == L' ')) n--;
    if (n == 0 || len > INT_MAX) return 0;
    return (size_t)WideCharToMultiByte(CP_UTF8, 0, text, (int)n, (char *)out, (int)len, NULL, NULL);
}

// Renames within a volume and refuses to replace an existing entry, even one created
// concurrently. Returns 0 or a Win32 error.
uint32_t grif_win_move_new(const uint8_t *from, size_t from_len, const uint8_t *to, size_t to_len) {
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
uint32_t grif_win_open(const uint8_t *path, size_t len) {
    wchar_t *full = full_path(path, len);
    if (full == NULL) return ERROR_INVALID_NAME;
    uint32_t error = shell_open(full, NULL);
    free(full);
    return error;
}

// Opens the folder in Explorer with the file selected.
uint32_t grif_win_reveal(const uint8_t *path, size_t len) {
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
int32_t grif_win_recycle(const uint8_t *path, size_t len) {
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
int32_t grif_win_copy_file(const uint8_t *path, size_t len) {
    return with_item(path, len, copy_item, NULL);
}

static HRESULT drag_item(IShellItem *item, void *context) {
    (void)context;
    IDataObject *data = NULL;
    HRESULT hr = file_data(item, &data);
    if (SUCCEEDED(hr) && GetKeyState(VK_LBUTTON) < 0) {
        // Hand the window's pointer capture to OLE; Windows supplies the drop source and image.
        (void)ReleaseCapture();
        DWORD effect = DROPEFFECT_NONE;
        hr = SHDoDragDrop(NULL, data, NULL, DROPEFFECT_COPY, &effect);
    }
    RELEASE(data);
    return hr;
}

// Runs the modal drag loop. Call on the window's thread while the left button is down;
// cancelling is a normal outcome.
int32_t grif_win_drag_file(const uint8_t *path, size_t len) {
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
int32_t grif_win_offered_file(const uint8_t *path, size_t path_len, uint8_t *out, size_t len, uint32_t *count, uint32_t *written) {
    *count = 0;
    *written = 0;
    Offer offer = {out, len, count, written};
    return with_item(path, path_len, offer_item, &offer);
}

// ---- Start with Windows ------------------------------------------------------------------

// The per-user key Windows reads at sign-in.
static const wchar_t RUN_KEY[] = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";

// The running executable's path as UTF-8; returns the bytes written, 0 on failure.
size_t grif_win_exe_path(uint8_t *out, size_t len) {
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

int32_t grif_win_run_exists(const uint8_t *name, size_t len) {
    wchar_t *value = wide(name, len);
    bool found = value != NULL && RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, value, RRF_RT_ANY, NULL, NULL, NULL) == ERROR_SUCCESS;
    free(value);
    return found;
}

// Sets the `name` value to `command`. Returns 0 or a Win32 error.
uint32_t grif_win_run_set(const uint8_t *name, size_t name_len, const uint8_t *command, size_t command_len) {
    wchar_t *value = wide(name, name_len), *text = wide(command, command_len);
    LSTATUS status = ERROR_INVALID_PARAMETER;
    if (value != NULL && text != NULL) {
        status = RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, value, REG_SZ, text, (DWORD)((wcslen(text) + 1) * sizeof *text));
    }
    free(value);
    free(text);
    return (uint32_t)status;
}

// Deletes the `name` value; a missing value is fine. Returns 0 or a Win32 error.
uint32_t grif_win_run_delete(const uint8_t *name, size_t len) {
    wchar_t *value = wide(name, len);
    LSTATUS status = value == NULL ? ERROR_INVALID_PARAMETER : RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, value);
    free(value);
    return status == ERROR_FILE_NOT_FOUND ? 0 : (uint32_t)status;
}