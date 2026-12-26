// The macOS side of the ports in `src/native.blood`.
//
// Desktop coordinates are pixels. macOS places displays in points, so with different scales their
// pixels have no common plane: Grif spreads the origins by the largest scale, and then no two
// displays overlap. Within a display every pixel counts one.
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <ServiceManagement/ServiceManagement.h>
#import <Security/Security.h>
#include <signal.h>
#import <UserNotifications/UserNotifications.h>
#include <errno.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <math.h>
#include <time.h>
#include <unistd.h>

enum { WAIT_SECONDS = 10, ERROR_UNKNOWN = -1 };

// ---- Desktop -----------------------------------------------------------------------------

void grif_enable_dpi_awareness(void) {}

typedef struct { int32_t x, y, w, h; double scale; } Geometry;

// Pixels per point, 0 when the display is gone.
static double display_scale(CGDirectDisplayID id) {
    CGDisplayModeRef mode = CGDisplayCopyDisplayMode(id);
    if (mode == NULL) return 0;
    size_t points = CGDisplayModeGetWidth(mode), pixels = CGDisplayModeGetPixelWidth(mode);
    CGDisplayModeRelease(mode);
    return points == 0 ? 0 : (double)pixels / (double)points;
}

static bool display_geometry(CGDirectDisplayID id, Geometry *out) {
    CGDirectDisplayID ids[32];
    uint32_t n = 0;
    double s = display_scale(id), spread = s;
    CGRect r = CGDisplayBounds(id);
    if (s <= 0 || CGRectIsEmpty(r) || CGGetActiveDisplayList(32, ids, &n) != kCGErrorSuccess) return false;
    for (uint32_t i = 0; i < n; i++) spread = fmax(spread, display_scale(ids[i]));
    *out = (Geometry){(int32_t)lround(r.origin.x * spread), (int32_t)lround(r.origin.y * spread),
                      (int32_t)lround(r.size.width * s), (int32_t)lround(r.size.height * s), s};
    return true;
}

int64_t grif_monitor_at(int32_t x, int32_t y) {
    CGDirectDisplayID ids[32];
    uint32_t n = 0;
    if (CGGetActiveDisplayList(32, ids, &n) != kCGErrorSuccess) return 0;
    for (uint32_t i = 0; i < n; i++) {
        Geometry g;
        if (display_geometry(ids[i], &g) && x >= g.x && y >= g.y && x < g.x + g.w && y < g.y + g.h) return ids[i];
    }
    return 0;
}

// Fills the displays, as many as fit, and returns how many.
int32_t grif_monitors(int64_t *out, size_t len) {
    CGDirectDisplayID ids[32];
    uint32_t n = 0;
    if (CGGetActiveDisplayList(32, ids, &n) != kCGErrorSuccess) return 0;
    if (n > len) n = (uint32_t)len;
    for (uint32_t i = 0; i < n; i++) out[i] = ids[i];
    return (int32_t)n;
}

// Fills `[left, top, width, height, dpi]`, where 96 dpi is a scale of 1; 0 when the display is gone.
int32_t grif_monitor_geometry(int64_t monitor, int32_t *out, size_t len) {
    Geometry g;
    if (len < 5 || monitor <= 0 || monitor > UINT32_MAX || !CGDisplayIsActive((CGDirectDisplayID)monitor)) return 0;
    if (!display_geometry((CGDirectDisplayID)monitor, &g)) return 0;
    out[0] = g.x;
    out[1] = g.y;
    out[2] = g.w;
    out[3] = g.h;
    out[4] = (int32_t)lround(g.scale * 96);
    return 1;
}

// A place in macOS's points as `[x, y]` in desktop pixels; false when no display has it.
static bool desktop_place(CGPoint p, int32_t out[2]) {
    CGDirectDisplayID id;
    uint32_t n = 0;
    Geometry g;
    if (CGGetDisplaysWithPoint(p, 1, &id, &n) != kCGErrorSuccess || n == 0 || !display_geometry(id, &g)) return false;
    CGPoint origin = CGDisplayBounds(id).origin;
    out[0] = g.x + (int32_t)floor((p.x - origin.x) * g.scale);
    out[1] = g.y + (int32_t)floor((p.y - origin.y) * g.scale);
    return true;
}

static bool pointer_place(CGPoint *out) {
    CGEventRef event = CGEventCreate(NULL);
    if (event == NULL) return false;
    *out = CGEventGetLocation(event);
    CFRelease(event);
    return true;
}

// Fills `[x, y]` in desktop pixels; 0 when macOS does not tell.
int32_t grif_cursor(int32_t *out, size_t len) {
    CGPoint p;
    return len >= 2 && pointer_place(&p) && desktop_place(p, out);
}

// The process with the topmost window at a place in points, and that window's frame; 0 when there
// is none. Skips Grif, the desktop, the Dock and the menu bar.
static pid_t window_under(CGPoint at, CGRect *frame) {
    // Front to back.
    NSArray<NSDictionary *> *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    for (NSDictionary *window in windows) {
        NSInteger layer = [window[(__bridge NSString *)kCGWindowLayer] integerValue];
        pid_t owner = [window[(__bridge NSString *)kCGWindowOwnerPID] intValue];
        if (owner != getpid() && layer >= 0 && layer < kCGDockWindowLevel && [window[(__bridge NSString *)kCGWindowAlpha] doubleValue] > 0 &&
            CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)window[(__bridge NSString *)kCGWindowBounds], frame) &&
            CGRectContainsPoint(*frame, at)) {
            return owner;
        }
    }
    return 0;
}

// Fills `[left, top, right, bottom]` of the topmost window at a desktop point, in the pixels of the
// display under it; 0 when there is none.
int32_t grif_window_at(int32_t x, int32_t y, int32_t *out, size_t len) {
    @autoreleasepool {
        CGDirectDisplayID id = (CGDirectDisplayID)grif_monitor_at(x, y);
        Geometry g;
        if (len < 4 || id == 0 || !display_geometry(id, &g)) return 0;
        CGPoint origin = CGDisplayBounds(id).origin;
        CGPoint at = CGPointMake(origin.x + (x - g.x + 0.5) / g.scale, origin.y + (y - g.y + 0.5) / g.scale);
        CGRect frame;
        if (window_under(at, &frame) == 0) return 0;
        out[0] = g.x + (int32_t)lround((frame.origin.x - origin.x) * g.scale);
        out[1] = g.y + (int32_t)lround((frame.origin.y - origin.y) * g.scale);
        out[2] = g.x + (int32_t)lround((CGRectGetMaxX(frame) - origin.x) * g.scale);
        out[3] = g.y + (int32_t)lround((CGRectGetMaxY(frame) - origin.y) * g.scale);
        return 1;
    }
}

void grif_local_time(uint16_t *out, size_t len) {
    if (len < 6) return;
    time_t now = time(NULL);
    struct tm t;
    localtime_r(&now, &t);
    out[0] = (uint16_t)(t.tm_year + 1900);
    out[1] = (uint16_t)(t.tm_mon + 1);
    out[2] = (uint16_t)t.tm_mday;
    out[3] = (uint16_t)t.tm_hour;
    out[4] = (uint16_t)t.tm_min;
    out[5] = (uint16_t)t.tm_sec;
}

// The host clock in 100 ns units, the base of the frames' presentation times.
int64_t grif_ticks(void) { return (int64_t)(clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 100); }

// ---- ScreenCaptureKit --------------------------------------------------------------------

@interface GrifCapture : NSObject <SCStreamOutput, SCStreamDelegate> {
  @public
    NSCondition *lock;
    dispatch_queue_t frames;
    SCStream *stream;
    CGDirectDisplayID display;
    Geometry geometry;
    size_t w, h;
    // The latest frame nobody has taken yet; a newer one replaces it, so memory stays bounded.
    uint8_t *latest;
    int64_t ticks;
    bool fresh, closed, broken;
}
@end

@implementation GrifCapture
- (void)dealloc { free(latest); }

- (void)stream:(SCStream *)s didStopWithError:(NSError *)error {
    [lock lock];
    closed = true;
    [lock broadcast];
    [lock unlock];
}

- (void)stream:(SCStream *)s didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    if (type != SCStreamOutputTypeScreen || !CMSampleBufferIsValid(sample)) return;
    CFArrayRef list = CMSampleBufferGetSampleAttachmentsArray(sample, false);
    if (list == NULL || CFArrayGetCount(list) == 0) return;
    NSDictionary *info = (__bridge NSDictionary *)CFArrayGetValueAtIndex(list, 0);
    // Idle means that nothing changed.
    if ([info[SCStreamFrameInfoStatus] integerValue] != SCFrameStatusComplete) return;
    CVPixelBufferRef pixels = CMSampleBufferGetImageBuffer(sample);
    if (pixels == NULL) return;
    CMTime at = CMTimeConvertScale(CMSampleBufferGetPresentationTimeStamp(sample), 10000000, kCMTimeRoundingMethod_RoundTowardZero);

    bool fits = CVPixelBufferGetWidth(pixels) == w && CVPixelBufferGetHeight(pixels) == h &&
                CVPixelBufferGetPixelFormatType(pixels) == kCVPixelFormatType_32BGRA;
    bool readable = fits && CVPixelBufferLockBaseAddress(pixels, kCVPixelBufferLock_ReadOnly) == kCVReturnSuccess;
    [lock lock];
    if (readable) {
        const uint8_t *base = CVPixelBufferGetBaseAddress(pixels);
        size_t stride = CVPixelBufferGetBytesPerRow(pixels);
        for (size_t y = 0; y < h; y++) {
            const uint8_t *from = base + y * stride;
            uint8_t *to = latest + y * w * 4;
            for (size_t x = 0; x < w * 4; x += 4) {
                to[x] = from[x + 2];
                to[x + 1] = from[x + 1];
                to[x + 2] = from[x];
                to[x + 3] = 255;
            }
        }
        ticks = CMTIME_IS_NUMERIC(at) ? at.value : grif_ticks();
        fresh = true;
    } else {
        broken = true;
    }
    [lock broadcast];
    [lock unlock];
    if (readable) CVPixelBufferUnlockBaseAddress(pixels, kCVPixelBufferLock_ReadOnly);
}
@end

static int32_t failure(NSError *error) {
    return error.code < 0 && error.code >= INT32_MIN ? (int32_t)error.code : ERROR_UNKNOWN;
}

// Waits for a completion handler; false when it never came.
static bool finished(dispatch_semaphore_t done) {
    return dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, WAIT_SECONDS * (int64_t)NSEC_PER_SEC)) == 0;
}

static int32_t start_capture(GrifCapture *c, CGRect area, bool cursor) {
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block SCShareableContent *content = nil;
    __block NSError *error = nil;
    [SCShareableContent getShareableContentExcludingDesktopWindows:NO
                                               onScreenWindowsOnly:NO
                                                 completionHandler:^(SCShareableContent *found, NSError *e) {
        content = found;
        error = e;
        dispatch_semaphore_signal(done);
    }];
    if (!finished(done)) return ERROR_UNKNOWN;
    if (content == nil) return failure(error);
    SCDisplay *display = nil;
    for (SCDisplay *d in content.displays) if (d.displayID == c->display) display = d;
    if (display == nil) return SCStreamErrorNoCaptureSource;
    // Listed only once this process has a window; without one there is nothing to leave out.
    NSMutableArray<SCRunningApplication *> *own = [NSMutableArray new];
    for (SCRunningApplication *app in content.applications) if (app.processID == getpid()) [own addObject:app];
    SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:display excludingApplications:own exceptingWindows:@[]];

    SCStreamConfiguration *config = [SCStreamConfiguration new];
    config.sourceRect = area;
    config.width = c->w;
    config.height = c->h;
    config.pixelFormat = kCVPixelFormatType_32BGRA;
    config.colorSpaceName = kCGColorSpaceSRGB;
    config.showsCursor = cursor;
    config.queueDepth = 3;
    // Grif keeps at most 50 frames per second; the pipeline thins them to the chosen rate.
    config.minimumFrameInterval = CMTimeMake(1, 60);

    c->stream = [[SCStream alloc] initWithFilter:filter configuration:config delegate:c];
    if (![c->stream addStreamOutput:c type:SCStreamOutputTypeScreen sampleHandlerQueue:c->frames error:&error]) return failure(error);
    // Its own semaphore: a late answer must not signal the wait of another call.
    dispatch_semaphore_t started = dispatch_semaphore_create(0);
    __block NSError *refused = nil;
    [c->stream startCaptureWithCompletionHandler:^(NSError *e) {
        refused = e;
        dispatch_semaphore_signal(started);
    }];
    if (!finished(started)) return ERROR_UNKNOWN;
    return refused == nil ? 0 : failure(refused);
}

static void stop_capture(GrifCapture *c) {
    if (c->stream == nil) return;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    [c->stream stopCaptureWithCompletionHandler:^(NSError *e) { dispatch_semaphore_signal(done); }];
    (void)finished(done);
    // No callback is running after this.
    dispatch_sync(c->frames, ^{});
    c->stream = nil;
}

void grif_capture_warm(uint32_t on) { (void)on; }

// Starts capturing the `w` x `h` crop at `x, y` of a display, in pixels. Returns 0 or a negative
// error; on success `*out` is a handle for `grif_capture_next` and `grif_capture_stop`.
int32_t grif_capture_start(int64_t monitor, uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint32_t cursor, uint64_t *out) {
    @autoreleasepool {
        *out = 0;
        Geometry g;
        if (monitor <= 0 || monitor > UINT32_MAX || !display_geometry((CGDirectDisplayID)monitor, &g)) return ERROR_UNKNOWN;
        if (w == 0 || h == 0 || (uint64_t)x + w > (uint64_t)g.w || (uint64_t)y + h > (uint64_t)g.h) return ERROR_UNKNOWN;
        // Asks once; the answer only counts from the next start.
        if (!CGPreflightScreenCaptureAccess() && !CGRequestScreenCaptureAccess()) return SCStreamErrorUserDeclined;
        GrifCapture *c = [GrifCapture new];
        c->lock = [NSCondition new];
        c->frames = dispatch_queue_create("grif.capture", DISPATCH_QUEUE_SERIAL);
        c->display = (CGDirectDisplayID)monitor;
        c->geometry = g;
        c->w = w;
        c->h = h;
        c->latest = malloc((size_t)w * h * 4);
        if (c->latest == NULL) return ERROR_UNKNOWN;
        int32_t code = start_capture(c, CGRectMake(x / g.scale, y / g.scale, w / g.scale, h / g.scale), cursor != 0);
        if (code != 0) {
            stop_capture(c);
            return code;
        }
        *out = (uint64_t)(uintptr_t)CFBridgingRetain(c);
        return 0;
    }
}

enum { NEXT_NONE = 0, NEXT_FRAME = 1, NEXT_CLOSED = -1, NEXT_RESIZED = -2, NEXT_FAILED = -3 };

// Waits up to `timeout_ms` for the next frame and writes it to `out` (exactly w * h * 4 bytes).
int32_t grif_capture_next(uint64_t handle, uint32_t timeout_ms, uint8_t *out, size_t len, int64_t *ticks) {
    @autoreleasepool {
        *ticks = 0;
        GrifCapture *c = (__bridge GrifCapture *)(void *)(uintptr_t)handle;
        if (c == nil || len != c->w * c->h * 4) return NEXT_FAILED;
        Geometry now;
        if (!CGDisplayIsActive(c->display) || !display_geometry(c->display, &now)) return NEXT_CLOSED;
        if (now.w != c->geometry.w || now.h != c->geometry.h || now.scale != c->geometry.scale) return NEXT_RESIZED;
        NSDate *until = [NSDate dateWithTimeIntervalSinceNow:timeout_ms / 1000.0];
        int32_t result = NEXT_NONE;
        [c->lock lock];
        while (!c->fresh && !c->closed && !c->broken && [c->lock waitUntilDate:until]) {}
        if (c->fresh) {
            memcpy(out, c->latest, len);
            *ticks = c->ticks;
            c->fresh = false;
            result = NEXT_FRAME;
        } else if (c->closed) {
            result = NEXT_CLOSED;
        } else if (c->broken) {
            result = NEXT_FAILED;
        }
        [c->lock unlock];
        return result;
    }
}

void grif_capture_stop(uint64_t handle) {
    if (handle == 0) return;
    @autoreleasepool {
        GrifCapture *c = CFBridgingRelease((void *)(uintptr_t)handle);
        stop_capture(c);
    }
}

// ---- Files -------------------------------------------------------------------------------

static char *text_of(const uint8_t *bytes, size_t len) {
    if (len == 0 || memchr(bytes, 0, len) != NULL) return NULL;
    return strndup((const char *)bytes, len);
}

// Renames within a volume and refuses to replace an existing entry, even one created
// concurrently. Returns 0 or an errno.
uint32_t grif_move_new(const uint8_t *from, size_t from_len, const uint8_t *to, size_t to_len) {
    char *source = text_of(from, from_len), *target = text_of(to, to_len);
    int error = EINVAL;
    if (source != NULL && target != NULL) {
        error = renamex_np(source, target, RENAME_EXCL) == 0 ? 0 : errno;
        // Volumes without that flag, such as some network ones: a hard link never replaces either.
        if (error == ENOTSUP) {
            error = link(source, target) == 0 ? 0 : errno;
            if (error == 0) (void)unlink(source);
        }
    }
    free(source);
    free(target);
    return (uint32_t)error;
}

size_t grif_error_text(uint32_t code, uint8_t *out, size_t len) {
    char text[256];
    if (code > INT_MAX || strerror_r((int)code, text, sizeof text) != 0) return 0;
    size_t n = strlen(text);
    if (n > len) return 0;
    memcpy(out, text, n);
    return n;
}

int64_t grif_env(const uint8_t *name, size_t name_len, uint8_t *out, size_t len) {
    char *key = text_of(name, name_len);
    const char *value = key != NULL ? getenv(key) : NULL;
    size_t n = value != NULL ? strlen(value) : 0;
    int64_t written = value != NULL && n <= len ? (int64_t)n : -1;
    if (written > 0) memcpy(out, value, n);
    free(key);
    return written;
}

void grif_log(const uint8_t *text, size_t len) {
    if (len < INT_MAX) fprintf(stderr, "%.*s\n", (int)len, (const char *)text);
}

// ---- Menu bar icon and shortcuts ---------------------------------------------------------

// AppKit and the Carbon hotkeys belong to the main thread, which `ui_task` keeps running; Grif's
// app task calls from another. Only what needs an answer waits for the main thread. What the user
// does is queued for `grif_shell_next`.

enum { SHELL_MENU = 2, SHELL_HOTKEY = 3, SHELL_POINTER = 4, SHELL_KEY = 5, SHELL_NOTICE = 6, SHELL_LAUNCH = 7 };
enum { POINTER_MOVE = 0, POINTER_DOWN = 1, POINTER_UP = 2 };
enum { OVERLAY_FOCUS = 1, OVERLAY_CLICK_THROUGH = 2, OVERLAY_PRIVATE = 4 };
enum { MENU_ACTION = 0, MENU_DISABLED = 1, MENU_SEPARATOR = 2 };
enum { SHELL_ID_CAP = 64, SHELL_QUEUE = 64, SHELL_DATA = 5, OVERLAYS = 10, ICON_POINTS = 18 };
// What `Tray.register` expects from every system, with Windows' numbers.
enum { HOTKEY_NO_KEY = 1168, HOTKEY_TAKEN = 1409 };

// `data` by kind: menu [id length]; hotkey [id]; pointer [overlay, phase, x, y, MOD_* flags];
// key [overlay, Windows virtual key, MOD_* flags, 1 when repeated]; launch [1 to quit].
typedef struct {
    int32_t kind;
    int32_t data[SHELL_DATA];
    uint8_t id[SHELL_ID_CAP];
} ShellEvent;

// Runs `work` on the main thread and waits. False when it did not start in time, and then it never runs.
static bool on_main(void (^work)(void)) {
    if (NSThread.isMainThread) {
        work();
        return true;
    }
    enum { WAITING, RUNNING, GIVEN_UP };
    __block atomic_int state = WAITING;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_main_queue(), ^{
        int expected = WAITING;
        if (atomic_compare_exchange_strong(&state, &expected, RUNNING)) work();
        dispatch_semaphore_signal(done);
    });
    if (finished(done)) return true;
    int expected = WAITING;
    if (atomic_compare_exchange_strong(&state, &expected, GIVEN_UP)) return false;
    dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
    return true;
}

static void later_on_main(void (^work)(void)) {
    if (NSThread.isMainThread) work();
    else dispatch_async(dispatch_get_main_queue(), work);
}

// UTF-8 as a string, `nil` when it is malformed or has a NUL.
static NSString *string_of(const uint8_t *bytes, size_t len) {
    if (len == 0) return @"";
    if (memchr(bytes, 0, len) != NULL) return nil;
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

// Copies `text` as UTF-8 and returns its length; 0 when it does not fit.
static size_t put_text(NSString *text, uint8_t *out, size_t len) {
    size_t n = [text lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
    if (n == 0 || n > len) return 0;
    memcpy(out, text.UTF8String, n);
    return n;
}

static NSURL *file_url(const uint8_t *path, size_t len) {
    NSString *text = string_of(path, len);
    return text.length != 0 ? [NSURL fileURLWithPath:text] : nil;
}

// Opens a file with its default application or a folder in Finder. Returns 0 or an errno.
uint32_t grif_open(const uint8_t *path, size_t len) {
    @autoreleasepool {
        NSURL *url = file_url(path, len);
        if (url == nil) return EINVAL;
        if (![url checkResourceIsReachableAndReturnError:NULL]) return ENOENT;
        return [NSWorkspace.sharedWorkspace openURL:url] ? 0 : EIO;
    }
}

// Puts the file itself on the clipboard. Returns 0 or a negative errno.
int32_t grif_copy_file(const uint8_t *path, size_t len) {
    @autoreleasepool {
        NSURL *url = file_url(path, len);
        if (url == nil) return -EINVAL;
        __block bool done = false;
        bool ran = on_main(^{
            [NSPasteboard.generalPasteboard clearContents];
            done = [NSPasteboard.generalPasteboard writeObjects:@[url]];
        });
        return !ran ? -ETIMEDOUT : done ? 0 : -EIO;
    }
}

static bool take_key(NSEvent *event);
static bool tell_launch(bool quit);

@interface GrifApplication : NSApplication
@end

@implementation GrifApplication
// `pkg/ui` asks for a Dock icon when its first window opens. Grif lives in the menu bar only.
- (BOOL)setActivationPolicy:(NSApplicationActivationPolicy)policy {
    return policy != NSApplicationActivationPolicyRegular && [super setActivationPolicy:policy];
}

- (NSEvent *)nextEventMatchingMask:(NSEventMask)mask untilDate:(NSDate *)until inMode:(NSRunLoopMode)mode dequeue:(BOOL)dequeue {
    for (;;) {
        NSEvent *event = [super nextEventMatchingMask:mask untilDate:until inMode:mode dequeue:dequeue];
        if (event == nil || !dequeue || !take_key(event)) return event;
    }
}

// Logging out, or "Quit" from another program. Grif ends by itself, after closing its recording.
- (void)quitAsked:(NSAppleEventDescriptor *)event reply:(NSAppleEventDescriptor *)reply {
    if (!tell_launch(true)) [self terminate:nil];
}

// Opened again, from Finder for example.
- (void)openAsked:(NSAppleEventDescriptor *)event reply:(NSAppleEventDescriptor *)reply {
    (void)tell_launch(false);
}
@end

// AppKit's own answers go through a delegate that is `pkg/ui`'s, and only while it has a window.
static void answer_system(void) {
    NSAppleEventManager *events = NSAppleEventManager.sharedAppleEventManager;
    [events setEventHandler:NSApp andSelector:@selector(quitAsked:reply:) forEventClass:kCoreEventClass andEventID:kAEQuitApplication];
    [events setEventHandler:NSApp andSelector:@selector(openAsked:reply:) forEventClass:kCoreEventClass andEventID:kAEReopenApplication];
}

@interface GrifMenuItem : NSObject {
  @public
    uint32_t kind;
    NSData *name;
    NSString *label;
}
@end
@implementation GrifMenuItem
@end

@class GrifPanel;

@interface GrifShell : NSObject <NSMenuDelegate, UNUserNotificationCenterDelegate> {
  @public
    // Main thread only.
    NSStatusItem *item;
    EventHandlerRef handler;
    NSMutableDictionary<NSNumber *, NSValue *> *hotkeys;
    OSType signature;
    GrifPanel *overlays[OVERLAYS];
    atomic_bool shown, notices_refused;
    // Guards everything below.
    NSCondition *lock;
    NSArray<GrifMenuItem *> *menu;
    NSMutableArray<GrifMenuItem *> *next;
    ShellEvent queue[SHELL_QUEUE];
    size_t head, queued;
    bool woken;
}
@end

// Drops the event when nobody has read the last 64.
static void shell_push(GrifShell *s, ShellEvent event) {
    [s->lock lock];
    ShellEvent *last = s->queued == 0 ? NULL : &s->queue[(s->head + s->queued - 1) % SHELL_QUEUE];
    // Only the latest of successive pointer moves matters.
    if (last != NULL && last->kind == SHELL_POINTER && event.kind == SHELL_POINTER && last->data[1] == POINTER_MOVE &&
        event.data[1] == POINTER_MOVE && last->data[0] == event.data[0]) {
        *last = event;
    } else if (s->queued < SHELL_QUEUE) {
        s->queue[(s->head + s->queued++) % SHELL_QUEUE] = event;
    }
    [s->lock signal];
    [s->lock unlock];
}

// The shell with the icon. Main thread only.
static __weak GrifShell *resident;

// Another launch, or the system, wants Grif in front or closed. False when no icon is there to hear it.
static bool tell_launch(bool quit) {
    GrifShell *s = resident;
    if (s == nil) return false;
    shell_push(s, (ShellEvent){.kind = SHELL_LAUNCH, .data = {quit}});
    return true;
}

@implementation GrifShell
// Filled when it opens, so a menu on screen stays as it is when a new one replaces it.
- (void)menuNeedsUpdate:(NSMenu *)open {
    [lock lock];
    NSArray<GrifMenuItem *> *items = menu;
    [lock unlock];
    [open removeAllItems];
    for (GrifMenuItem *from in items) {
        if (from->kind == MENU_SEPARATOR) {
            [open addItem:NSMenuItem.separatorItem];
            continue;
        }
        NSMenuItem *to = [open addItemWithTitle:from->label action:@selector(picked:) keyEquivalent:@""];
        to.target = self;
        to.enabled = from->kind == MENU_ACTION;
        to.representedObject = from->name;
    }
}

- (void)picked:(NSMenuItem *)sender {
    NSData *name = sender.representedObject;
    ShellEvent event = {.kind = SHELL_MENU, .data = {(int32_t)name.length}};
    memcpy(event.id, name.bytes, name.length);
    shell_push(self, event);
}

- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))done {
    done(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList);
}

- (void)userNotificationCenter:(UNUserNotificationCenter *)center
    didReceiveNotificationResponse:(UNNotificationResponse *)response
             withCompletionHandler:(void (^)(void))done {
    if ([response.actionIdentifier isEqual:UNNotificationDefaultActionIdentifier]) shell_push(self, (ShellEvent){.kind = SHELL_NOTICE});
    done();
}
@end

static OSStatus hotkey_pressed(EventHandlerCallRef next, EventRef event, void *context) {
    GrifShell *s = (__bridge GrifShell *)context;
    EventHotKeyID key = {0};
    OSStatus error = GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID, NULL, sizeof key, NULL, &key);
    if (error != noErr || key.signature != s->signature) return eventNotHandledErr;
    shell_push(s, (ShellEvent){.kind = SHELL_HOTKEY, .data = {(int32_t)key.id}});
    return noErr;
}

// Straight RGBA, drawn at the size of a menu bar icon.
static NSImage *shell_icon(const uint8_t *rgba, size_t len, uint32_t size) {
    NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
                                                                       pixelsWide:size
                                                                       pixelsHigh:size
                                                                    bitsPerSample:8
                                                                  samplesPerPixel:4
                                                                         hasAlpha:YES
                                                                         isPlanar:NO
                                                                   colorSpaceName:NSDeviceRGBColorSpace
                                                                     bitmapFormat:NSBitmapFormatAlphaNonpremultiplied
                                                                      bytesPerRow:(NSInteger)size * 4
                                                                     bitsPerPixel:32];
    if (bitmap == nil) return nil;
    memcpy(bitmap.bitmapData, rgba, len);
    NSImage *image = [[NSImage alloc] initWithSize:NSMakeSize(ICON_POINTS, ICON_POINTS)];
    [image addRepresentation:bitmap];
    return image;
}

static void show_icon(GrifShell *s, NSImage *image, NSString *tip) {
    // The class counts only for the first call in the process.
    [GrifApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    [NSApp finishLaunching];
    answer_system();
    s->item = [NSStatusBar.systemStatusBar statusItemWithLength:NSSquareStatusItemLength];
    s->item.button.image = image;
    s->item.button.toolTip = tip;
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    menu.delegate = s;
    s->item.menu = menu;
    atomic_store(&s->shown, s->item.button != nil);
    resident = s;
}

static void close_overlay(GrifShell *s, uint32_t slot);

static void close_shell(GrifShell *s) {
    if (resident == s) resident = nil;
    for (uint32_t i = 0; i < OVERLAYS; i++) close_overlay(s, i);
    for (NSValue *key in s->hotkeys.allValues) UnregisterEventHotKey(key.pointerValue);
    [s->hotkeys removeAllObjects];
    if (s->handler != NULL) RemoveEventHandler(s->handler);
    s->handler = NULL;
    if (s->item != nil) {
        [s->item.menu cancelTracking];
        [NSStatusBar.systemStatusBar removeStatusItem:s->item];
    }
    s->item = nil;
}

static GrifShell *shell_of(uint64_t handle) { return (__bridge GrifShell *)(void *)(uintptr_t)handle; }

// Shows the icon: `size` x `size` straight RGBA, or an empty slice for shortcuts without an icon.
// A click opens the menu, as with any menu bar icon, so event 1 never comes. Returns 0 or an errno.
uint32_t grif_shell_start(const uint8_t *rgba, size_t rgba_len, uint32_t size, const uint8_t *tip, size_t tip_len, uint64_t *handle) {
    @autoreleasepool {
        *handle = 0;
        NSString *text = string_of(tip, tip_len);
        if (text == nil || (rgba_len != 0 && (size == 0 || size > 256 || rgba_len != (size_t)size * size * 4))) return EINVAL;
        static atomic_uint shells;
        GrifShell *s = [GrifShell new];
        s->lock = [NSCondition new];
        s->hotkeys = [NSMutableDictionary new];
        s->signature = 'Grif' + atomic_fetch_add(&shells, 1);
        __block OSStatus error = noErr;
        bool ran = on_main(^{
            NSImage *image = rgba_len != 0 ? shell_icon(rgba, rgba_len, size) : nil;
            if (rgba_len != 0 && image == nil) {
                error = memFullErr;
                return;
            }
            EventTypeSpec pressed = {kEventClassKeyboard, kEventHotKeyPressed};
            error = InstallEventHandler(GetApplicationEventTarget(), hotkey_pressed, 1, &pressed, (__bridge void *)s, &s->handler);
            if (error == noErr && image != nil) show_icon(s, image, text);
        });
        if (!ran) return ETIMEDOUT;
        if (error != noErr) return error == memFullErr ? ENOMEM : EIO;
        *handle = (uint64_t)(uintptr_t)CFBridgingRetain(s);
        return 0;
    }
}

// Removes the icon, the menu and every hotkey. No other call may be using the handle.
void grif_shell_stop(uint64_t handle) {
    if (handle == 0) return;
    @autoreleasepool {
        GrifShell *s = CFBridgingRelease((void *)(uintptr_t)handle);
        later_on_main(^{ close_shell(s); });
    }
}

// Whether the menu bar has the icon. macOS hides icons that do not fit, and does not say so.
int32_t grif_shell_shown(uint64_t handle) { return atomic_load(&shell_of(handle)->shown); }

uint32_t grif_shell_tooltip(uint64_t handle, const uint8_t *tip, size_t tip_len) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        NSString *text = string_of(tip, tip_len);
        if (text == nil) return EINVAL;
        later_on_main(^{ s->item.button.toolTip = text; });
        return 0;
    }
}

// Adds an item to the menu being built: 0 action, 1 disabled, 2 separator. "&&" stands for "&".
uint32_t grif_shell_menu_add(uint64_t handle, uint32_t kind, const uint8_t *id, size_t id_len, const uint8_t *label, size_t label_len) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        NSString *text = string_of(label, label_len);
        if (text == nil || id_len > SHELL_ID_CAP || kind > MENU_SEPARATOR) return EINVAL;
        GrifMenuItem *item = [GrifMenuItem new];
        item->kind = kind;
        item->name = [NSData dataWithBytes:id length:id_len];
        item->label = [text stringByReplacingOccurrencesOfString:@"&&" withString:@"&"];
        [s->lock lock];
        if (s->next == nil) s->next = [NSMutableArray new];
        [s->next addObject:item];
        [s->lock unlock];
        return 0;
    }
}

// Ends the menu being built. `keep` makes it the menu of the next click; 0 drops it.
void grif_shell_menu_end(uint64_t handle, uint32_t keep) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        [s->lock lock];
        if (keep != 0) s->menu = s->next;
        s->next = nil;
        [s->lock unlock];
    }
}

// Set 1 scan codes and the key at the same place of a Mac keyboard. Both name places, not letters.
// F21 to F24 have no place on one; Help is where Insert would be.
static const struct { uint16_t scan, key; } KEYS[] = {
    {0x1e, kVK_ANSI_A}, {0x30, kVK_ANSI_B}, {0x2e, kVK_ANSI_C}, {0x20, kVK_ANSI_D}, {0x12, kVK_ANSI_E}, {0x21, kVK_ANSI_F},
    {0x22, kVK_ANSI_G}, {0x23, kVK_ANSI_H}, {0x17, kVK_ANSI_I}, {0x24, kVK_ANSI_J}, {0x25, kVK_ANSI_K}, {0x26, kVK_ANSI_L},
    {0x32, kVK_ANSI_M}, {0x31, kVK_ANSI_N}, {0x18, kVK_ANSI_O}, {0x19, kVK_ANSI_P}, {0x10, kVK_ANSI_Q}, {0x13, kVK_ANSI_R},
    {0x1f, kVK_ANSI_S}, {0x14, kVK_ANSI_T}, {0x16, kVK_ANSI_U}, {0x2f, kVK_ANSI_V}, {0x11, kVK_ANSI_W}, {0x2d, kVK_ANSI_X},
    {0x15, kVK_ANSI_Y}, {0x2c, kVK_ANSI_Z},
    {0x0b, kVK_ANSI_0}, {0x02, kVK_ANSI_1}, {0x03, kVK_ANSI_2}, {0x04, kVK_ANSI_3}, {0x05, kVK_ANSI_4},
    {0x06, kVK_ANSI_5}, {0x07, kVK_ANSI_6}, {0x08, kVK_ANSI_7}, {0x09, kVK_ANSI_8}, {0x0a, kVK_ANSI_9},
    {0x01, kVK_Escape}, {0x1c, kVK_Return}, {0x39, kVK_Space}, {0x0f, kVK_Tab}, {0x0e, kVK_Delete},
    {0xe053, kVK_ForwardDelete}, {0xe052, kVK_Help}, {0xe047, kVK_Home}, {0xe04f, kVK_End},
    {0xe049, kVK_PageUp}, {0xe051, kVK_PageDown},
    {0xe04b, kVK_LeftArrow}, {0xe04d, kVK_RightArrow}, {0xe048, kVK_UpArrow}, {0xe050, kVK_DownArrow},
    {0x0c, kVK_ANSI_Minus}, {0x0d, kVK_ANSI_Equal}, {0x33, kVK_ANSI_Comma}, {0x34, kVK_ANSI_Period}, {0x35, kVK_ANSI_Slash},
    {0x27, kVK_ANSI_Semicolon}, {0x28, kVK_ANSI_Quote}, {0x1a, kVK_ANSI_LeftBracket}, {0x1b, kVK_ANSI_RightBracket},
    {0x2b, kVK_ANSI_Backslash}, {0x29, kVK_ANSI_Grave},
    {0x3b, kVK_F1}, {0x3c, kVK_F2}, {0x3d, kVK_F3}, {0x3e, kVK_F4}, {0x3f, kVK_F5}, {0x40, kVK_F6}, {0x41, kVK_F7},
    {0x42, kVK_F8}, {0x43, kVK_F9}, {0x44, kVK_F10}, {0x57, kVK_F11}, {0x58, kVK_F12}, {0x64, kVK_F13}, {0x65, kVK_F14},
    {0x66, kVK_F15}, {0x67, kVK_F16}, {0x68, kVK_F17}, {0x69, kVK_F18}, {0x6a, kVK_F19}, {0x6b, kVK_F20},
};

// Registers a hotkey under `id` (1 to 0xbfff): MOD_* flags and a set 1 scan code. Returns 0,
// HOTKEY_TAKEN, HOTKEY_NO_KEY or an errno. macOS refuses only what this process holds or another
// holds exclusively: two programs may share a shortcut, and then both get it.
uint32_t grif_shell_register(uint64_t handle, uint32_t id, uint32_t mods, uint32_t scan) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        if (id == 0 || id > 0xbfff || mods > 0xf) return EINVAL;
        size_t at = 0;
        while (at < sizeof KEYS / sizeof *KEYS && KEYS[at].scan != scan) at++;
        if (at == sizeof KEYS / sizeof *KEYS) return HOTKEY_NO_KEY;
        UInt32 flags = (mods & 1 ? optionKey : 0) | (mods & 2 ? controlKey : 0) | (mods & 4 ? shiftKey : 0) | (mods & 8 ? cmdKey : 0);
        __block OSStatus error = noErr;
        bool ran = on_main(^{
            EventHotKeyRef key = NULL;
            error = RegisterEventHotKey(KEYS[at].key, flags, (EventHotKeyID){s->signature, id}, GetApplicationEventTarget(), 0, &key);
            if (error == noErr) s->hotkeys[@(id)] = [NSValue valueWithPointer:key];
        });
        if (!ran) return ETIMEDOUT;
        return error == noErr ? 0 : error == eventHotKeyExistsErr ? HOTKEY_TAKEN : EIO;
    }
}

uint32_t grif_shell_unregister(uint64_t handle, uint32_t id) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        later_on_main(^{
            NSValue *key = s->hotkeys[@(id)];
            if (key != nil) UnregisterEventHotKey(key.pointerValue);
            [s->hotkeys removeObjectForKey:@(id)];
        });
        return 0;
    }
}

// Waits for the next event: 0 none, 2 menu item (`out` gets its id and `info` its length), 3 hotkey
// (`info` gets its id), 4 pointer, 5 key and 7 launch (as `ShellEvent` describes), 6 notice clicked.
int32_t grif_shell_next(uint64_t handle, uint32_t timeout_ms, uint8_t *out, size_t len, int32_t *info, size_t info_len) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        if (len < SHELL_ID_CAP || info_len < SHELL_DATA) return 0;
        ShellEvent event = {0};
        NSDate *until = [NSDate dateWithTimeIntervalSinceNow:timeout_ms / 1000.0];
        [s->lock lock];
        while (s->queued == 0 && !s->woken && [s->lock waitUntilDate:until]) {}
        if (s->queued != 0) {
            event = s->queue[s->head];
            s->head = (s->head + 1) % SHELL_QUEUE;
            s->queued--;
        } else {
            s->woken = false;
        }
        [s->lock unlock];
        memcpy(info, event.data, sizeof event.data);
        memcpy(out, event.id, sizeof event.id);
        return event.kind;
    }
}

// Makes the current or the next `grif_shell_next` return at once.
void grif_shell_wake(uint64_t handle) {
    GrifShell *s = shell_of(handle);
    [s->lock lock];
    s->woken = true;
    [s->lock signal];
    [s->lock unlock];
}

// Shows a notification, in place of the last one. A click on it becomes event 6. macOS asks the user
// first; once refused, and for a program outside an app bundle, this returns an errno.
uint32_t grif_shell_notice(uint64_t handle, const uint8_t *title, size_t title_len, const uint8_t *text, size_t text_len, uint32_t error) {
    @autoreleasepool {
        (void)error;
        GrifShell *s = shell_of(handle);
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        NSString *head = string_of(title, title_len), *body = string_of(text, text_len);
        if (head == nil || body == nil) return EINVAL;
        // Without an identifier the notification center raises an exception.
        if (NSBundle.mainBundle.bundleIdentifier == nil) return ENOTSUP;
        if (atomic_load(&s->notices_refused)) return EPERM;
        content.title = head;
        content.body = body;
        UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
        center.delegate = s;
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:@"grif" content:content trigger:nil];
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert completionHandler:^(BOOL granted, NSError *refusal) {
            atomic_store(&s->notices_refused, !granted);
            if (granted) [center addNotificationRequest:request withCompletionHandler:nil];
            else fprintf(stderr, "%s: %s (no notice: %s)\n", head.UTF8String, body.UTF8String, refusal.localizedDescription.UTF8String ?: "refused in System Settings");
        }];
        return 0;
    }
}

// ---- Overlays ----------------------------------------------------------------------------

// The selector and the recording controls: borderless panels that take the keyboard without making
// Grif the active app, so the program below keeps its look and its open menus. Drawings and pointer
// positions are in pixels of the overlay; AppKit wants points.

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

static CTFontRef overlay_font(int64_t height, int64_t weight) CF_RETURNS_RETAINED {
    static CTFontDescriptorRef faces[3];
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        const struct { const uint8_t *data; size_t size; } files[] = {
            {INTER_REGULAR, sizeof INTER_REGULAR}, {INTER_MEDIUM, sizeof INTER_MEDIUM}, {INTER_SEMIBOLD, sizeof INTER_SEMIBOLD}};
        for (size_t i = 0; i < 3; i++) {
            CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, files[i].data, (CFIndex)files[i].size, kCFAllocatorNull);
            faces[i] = CTFontManagerCreateFontDescriptorFromData(data);
            CFRelease(data);
        }
    });
    CTFontDescriptorRef face = faces[weight >= 600 ? 2 : weight >= 500 ? 1 : 0];
    return face != NULL ? CTFontCreateWithFontDescriptor(face, (CGFloat)height, NULL)
                        : CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, (CGFloat)height, NULL);
}

// One line of overlay text; `NULL` when the text is malformed.
static CTLineRef overlay_line(const uint8_t *text, size_t len, int64_t height, int64_t weight, CGColorRef color) CF_RETURNS_RETAINED {
    NSString *string = string_of(text, len);
    if (string == nil) return NULL;
    CTFontRef font = overlay_font(height, weight);
    NSMutableDictionary *look = [NSMutableDictionary dictionaryWithObject:(__bridge id)font forKey:(id)kCTFontAttributeName];
    if (color != NULL) look[(id)kCTForegroundColorAttributeName] = (__bridge id)color;
    CFRelease(font);
    return CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc] initWithString:string attributes:look]);
}

// Width in pixels of one line of overlay text.
int32_t grif_text_width(const uint8_t *text, size_t len, uint32_t height, uint32_t weight) {
    @autoreleasepool {
        if (height == 0 || height > 1000 || weight > 1000) return 0;
        CTLineRef line = overlay_line(text, len, height, weight, NULL);
        if (line == NULL) return 0;
        double width = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
        CFRelease(line);
        return (int32_t)ceil(width);
    }
}

// One line of a drawing, in pixels of its overlay. Colors are straight 0xAARRGGBB.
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
static_assert(sizeof(Shape) == SHAPE_WORDS * sizeof(int64_t));

@interface GrifPanel : NSPanel {
  @public
    bool takes_keys;
}
@end

@implementation GrifPanel
- (BOOL)canBecomeKeyWindow { return takes_keys; }
- (BOOL)canBecomeMainWindow { return NO; }
// The selector also covers the menu bar.
- (NSRect)constrainFrameRect:(NSRect)frame toScreen:(NSScreen *)screen { return frame; }
@end

@interface GrifOverlay : NSView {
  @public
    // `nil` once closed: a window on its way out no longer speaks for its slot.
    GrifShell *shell;
    uint32_t slot;
    // Pixels per point, and the overlay's place inside the window, whose frame has whole points.
    CGFloat scale;
    NSPoint inset;
    // The overlay's corner in desktop pixels.
    NSPoint corner;
    NSData *shapes, *text;
    NSCursor *cursor;
    bool pressed;
}
- (void)press:(NSPoint)at phase:(int32_t)phase flags:(NSEventModifierFlags)flags;
@end

// What screen readers get for a line of text or a button. Pressing is a click in its middle.
@interface GrifOverlayElement : NSAccessibilityElement {
  @public
    __weak GrifOverlay *overlay;
    NSPoint middle;
}
@end

@implementation GrifOverlayElement
- (BOOL)accessibilityPerformPress {
    GrifOverlay *o = overlay;
    if (o == nil || o->shell == nil || ![self.accessibilityRole isEqual:NSAccessibilityButtonRole]) return NO;
    [o press:middle phase:POINTER_DOWN flags:0];
    [o press:middle phase:POINTER_UP flags:0];
    return YES;
}
@end

static CGColorRef color_of(int64_t argb) CF_RETURNS_RETAINED {
    return CGColorCreateSRGB((argb >> 16 & 255) / 255.0, (argb >> 8 & 255) / 255.0, (argb & 255) / 255.0, (argb >> 24 & 255) / 255.0);
}

static CGRect shape_box(const Shape *s) { return CGRectMake(s->x, s->y, s->w, s->h); }

static void paint_shape(CGContextRef c, const Shape *s, const uint8_t *text) {
    CGRect box = shape_box(s);
    CGColorRef color = color_of(s->color);
    CGContextSaveGState(c);
    CGContextSetFillColorWithColor(c, color);
    CGContextSetShouldAntialias(c, false);
    switch (s->kind) {
    case SHAPE_FILL:
        if (s->size > 0) {
            CGFloat radius = fmin(s->size, fmin(s->w, s->h) / 2.0);
            CGPathRef path = CGPathCreateWithRoundedRect(box, radius, radius, NULL);
            CGContextSetShouldAntialias(c, true);
            CGContextAddPath(c, path);
            CGContextFillPath(c);
            CGPathRelease(path);
        } else {
            CGContextFillRect(c, box);
        }
        break;
    case SHAPE_REPLACE:
        CGContextSetBlendMode(c, kCGBlendModeCopy);
        CGContextFillRect(c, box);
        break;
    case SHAPE_BORDER: {
        CGFloat x = MIN(s->size, (s->w + 1) / 2), y = MIN(s->size, (s->h + 1) / 2);
        CGRect sides[] = {CGRectMake(s->x, s->y, s->w, y), CGRectMake(s->x, s->y + s->h - y, s->w, y),
                          CGRectMake(s->x, s->y + y, x, s->h - 2 * y), CGRectMake(s->x + s->w - x, s->y + y, x, s->h - 2 * y)};
        CGContextSetBlendMode(c, kCGBlendModeCopy);
        for (size_t i = 0; i < 4; i++) if (sides[i].size.width > 0 && sides[i].size.height > 0) CGContextFillRect(c, sides[i]);
        break;
    }
    case SHAPE_TEXT: {
        CTLineRef line = overlay_line(text + s->text, (size_t)s->text_len, s->size, s->weight, color);
        if (line == NULL) break;
        CGFloat ascent, descent, width = CTLineGetTypographicBounds(line, &ascent, &descent, NULL);
        CGContextSetShouldAntialias(c, true);
        CGContextSetShouldSmoothFonts(c, false);
        CGContextClipToRect(c, box);
        // The view counts downwards, glyphs upwards.
        CGContextSetTextMatrix(c, CGAffineTransformMakeScale(1, -1));
        CGContextSetTextPosition(c, s->centered != 0 ? s->x + (s->w - width) / 2 : s->x, round(s->y + (s->h - ascent - descent) / 2 + ascent));
        CTLineDraw(line, c);
        CFRelease(line);
        break;
    }
    default:
        break;
    }
    CGContextRestoreGState(c);
    CGColorRelease(color);
}

static size_t shape_count(NSData *shapes) { return shapes.length / sizeof(Shape); }

static bool same_shape(const Shape *a, const uint8_t *a_text, const Shape *b, const uint8_t *b_text) {
    Shape moved = *a;
    moved.text = b->text;
    return memcmp(&moved, b, sizeof moved) == 0 && memcmp(a_text + a->text, b_text + b->text, (size_t)a->text_len) == 0;
}

// The key as Windows numbers it, which is what `Selector.key` reads; 0 for one it has no use for.
static int32_t virtual_key(NSEvent *event) {
    static const struct { uint16_t key; int32_t number; } NUMBERS[] = {
        {kVK_Escape, 0x1b}, {kVK_Tab, 0x09}, {kVK_Return, 0x0d}, {kVK_ANSI_KeypadEnter, 0x0d}, {kVK_LeftArrow, 0x25}, {kVK_UpArrow, 0x26},
        {kVK_RightArrow, 0x27}, {kVK_DownArrow, 0x28}, {kVK_ANSI_1, 0x31}, {kVK_ANSI_2, 0x32}, {kVK_ANSI_3, 0x33},
        {kVK_ANSI_Keypad1, 0x61}, {kVK_ANSI_Keypad2, 0x62}, {kVK_ANSI_Keypad3, 0x63}};
    for (size_t i = 0; i < sizeof NUMBERS / sizeof *NUMBERS; i++) if (NUMBERS[i].key == event.keyCode) return NUMBERS[i].number;
    // Letters go by the layout. With Command, a layout without Latin letters answers in them.
    for (NSString *typed in @[[event charactersByApplyingModifiers:0] ?: @"", [event charactersByApplyingModifiers:NSEventModifierFlagCommand] ?: @""]) {
        unichar c = typed.length == 1 ? [typed.uppercaseString characterAtIndex:0] : 0;
        if (c >= 'A' && c <= 'Z') return c;
    }
    return 0;
}

// `MOD_*` flags. Command counts as Ctrl: it is the key for commands here.
static int32_t held_keys(NSEventModifierFlags flags) {
    return (flags & NSEventModifierFlagOption ? 1 : 0) | (flags & (NSEventModifierFlagControl | NSEventModifierFlagCommand) ? 2 : 0) |
           (flags & NSEventModifierFlagShift ? 4 : 0);
}

@implementation GrifOverlay
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    for (NSTrackingArea *area in self.trackingAreas) [self removeTrackingArea:area];
    NSTrackingAreaOptions options = NSTrackingMouseMoved | NSTrackingCursorUpdate | NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect options:options owner:self userInfo:nil]];
}

- (void)drawRect:(NSRect)dirty {
    CGContextRef c = NSGraphicsContext.currentContext.CGContext;
    CGContextClearRect(c, dirty);
    CGContextScaleCTM(c, 1 / scale, 1 / scale);
    CGContextTranslateCTM(c, inset.x, inset.y);
    CGRect wanted = CGContextGetClipBoundingBox(c);
    const Shape *s = shapes.bytes;
    for (size_t i = 0; i < shape_count(shapes); i++) if (CGRectIntersectsRect(shape_box(&s[i]), wanted)) paint_shape(c, &s[i], text.bytes);
}

- (NSRect)pointsOf:(CGRect)box {
    return NSMakeRect((box.origin.x + inset.x) / scale, (box.origin.y + inset.y) / scale, box.size.width / scale, box.size.height / scale);
}

// Repaints only what differs from the previous drawing.
- (void)show:(NSData *)next text:(NSData *)words {
    const Shape *a = shapes.bytes, *b = next.bytes;
    size_t old = shape_count(shapes), now = shape_count(next);
    CGRect dirty = CGRectNull;
    for (size_t i = 0; i < MAX(old, now); i++) {
        if (i < old && i < now && same_shape(&a[i], text.bytes, &b[i], words.bytes)) continue;
        if (i < old) dirty = CGRectUnion(dirty, shape_box(&a[i]));
        if (i < now) dirty = CGRectUnion(dirty, shape_box(&b[i]));
    }
    shapes = next;
    text = words;
    if (CGRectIsNull(dirty)) return;
    [self setNeedsDisplayInRect:NSIntegralRect([self pointsOf:dirty])];
    NSAccessibilityPostNotification(self, NSAccessibilityLayoutChangedNotification);
}

- (void)press:(NSPoint)at phase:(int32_t)phase flags:(NSEventModifierFlags)flags {
    if (shell == nil) return;
    shell_push(shell, (ShellEvent){.kind = SHELL_POINTER, .data = {(int32_t)slot, phase, (int32_t)at.x, (int32_t)at.y, held_keys(flags)}});
}

- (void)pointer:(NSEvent *)event phase:(int32_t)phase {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    CGEventRef raw = event.CGEvent;
    int32_t at[2];
    // A drag may have left for a display with another scale, where this view's points say nothing.
    if (!NSPointInRect(p, self.bounds) && raw != NULL && desktop_place(CGEventGetLocation(raw), at)) {
        [self press:NSMakePoint(at[0] - corner.x, at[1] - corner.y) phase:phase flags:event.modifierFlags];
        return;
    }
    [self press:NSMakePoint(floor(p.x * scale - inset.x), floor(p.y * scale - inset.y)) phase:phase flags:event.modifierFlags];
}

- (void)cursorUpdate:(NSEvent *)event { [cursor set]; }
- (void)mouseEntered:(NSEvent *)event { [cursor set]; }
- (void)mouseExited:(NSEvent *)event { [NSCursor.arrowCursor set]; }
- (void)mouseMoved:(NSEvent *)event {
    [cursor set];
    [self pointer:event phase:POINTER_MOVE];
}
- (void)mouseDragged:(NSEvent *)event { [self pointer:event phase:POINTER_MOVE]; }
- (void)mouseDown:(NSEvent *)event {
    // Control and a click ask for a menu, and there is none.
    pressed = true;
    [self pointer:event phase:POINTER_DOWN];
}
- (void)mouseUp:(NSEvent *)event {
    if (!pressed) return;
    pressed = false;
    [self pointer:event phase:POINTER_UP];
}

- (void)keyDown:(NSEvent *)event {
    int32_t key = virtual_key(event), held = held_keys(event.modifierFlags);
    // Command+W closes a window, and here that is Esc.
    if (key == 'W' && (event.modifierFlags & NSEventModifierFlagCommand) != 0) key = 0x1b;
    if (key != 0 && shell != nil) shell_push(shell, (ShellEvent){.kind = SHELL_KEY, .data = {(int32_t)slot, key, held, event.isARepeat}});
}
// Before the menus: with the selector open, Command+Z undoes a mask.
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (event.type != NSEventTypeKeyDown || !self.window.isKeyWindow) return NO;
    [self keyDown:event];
    return YES;
}

- (BOOL)isAccessibilityElement { return NO; }
- (NSArray *)accessibilityChildren {
    NSMutableArray *children = [NSMutableArray new];
    const Shape *all = shapes.bytes;
    size_t count = shape_count(shapes);
    for (size_t i = 0; i < count; i++) {
        const Shape *s = &all[i];
        bool button = s->kind == SHAPE_BUTTON, wanted = button || s->kind == SHAPE_TEXT;
        // The caption on a button is not a line of its own.
        for (size_t j = 0; j < count && wanted && !button; j++) {
            wanted = all[j].kind != SHAPE_BUTTON || !CGRectEqualToRect(shape_box(&all[j]), shape_box(s));
        }
        if (!wanted) continue;
        GrifOverlayElement *e = [GrifOverlayElement new];
        e->overlay = self;
        e->middle = NSMakePoint(s->x + s->w / 2, s->y + s->h / 2);
        NSString *name = string_of((const uint8_t *)text.bytes + s->text, (size_t)s->text_len);
        e.accessibilityRole = button ? NSAccessibilityButtonRole : NSAccessibilityStaticTextRole;
        e.accessibilityLabel = name;
        e.accessibilityValue = button ? (s->weight != 0 ? @1 : nil) : name;
        e.accessibilityParent = self;
        e.accessibilityFrame = [self.window convertRectToScreen:[self convertRect:[self pointsOf:shape_box(s)] toView:nil]];
        [children addObject:e];
    }
    return children;
}
@end

static void close_overlay(GrifShell *s, uint32_t slot) {
    GrifPanel *panel = s->overlays[slot];
    if (panel == nil) return;
    ((GrifOverlay *)panel.contentView)->shell = nil;
    s->overlays[slot] = nil;
    [panel orderOut:nil];
    [panel close];
}

// The display an overlay is on: the one that shows most of it.
static CGDirectDisplayID display_under(CGRect box, Geometry *out) {
    CGDirectDisplayID ids[32], best = 0;
    uint32_t n = 0;
    CGFloat most = 0;
    if (CGGetActiveDisplayList(32, ids, &n) != kCGErrorSuccess) return 0;
    for (uint32_t i = 0; i < n; i++) {
        Geometry g;
        if (!display_geometry(ids[i], &g)) continue;
        CGRect shared = CGRectIntersection(box, CGRectMake(g.x, g.y, g.w, g.h));
        CGFloat area = CGRectIsNull(shared) ? 0 : shared.size.width * shared.size.height;
        if (area > most) {
            most = area;
            best = ids[i];
            *out = g;
        }
    }
    return best;
}

static uint32_t open_overlay(GrifShell *s, uint32_t slot, CGRect box, uint32_t flags) {
    close_overlay(s, slot);
    // Input still queued for the previous window must not reach this one.
    [s->lock lock];
    size_t kept = 0;
    for (size_t i = 0; i < s->queued; i++) {
        ShellEvent event = s->queue[(s->head + i) % SHELL_QUEUE];
        bool stale = (event.kind == SHELL_POINTER || event.kind == SHELL_KEY) && event.data[0] == (int32_t)slot;
        if (!stale) s->queue[(s->head + kept++) % SHELL_QUEUE] = event;
    }
    s->queued = kept;
    [s->lock unlock];

    Geometry g;
    CGDirectDisplayID display = display_under(box, &g);
    if (display == 0) return ENODEV;
    CGRect screen = CGDisplayBounds(display);
    CGRect exact = CGRectMake(screen.origin.x + (box.origin.x - g.x) / g.scale, screen.origin.y + (box.origin.y - g.y) / g.scale,
                              box.size.width / g.scale, box.size.height / g.scale);
    CGRect frame = CGRectIntegral(exact);
    // AppKit counts upwards from the bottom of the main display.
    NSRect place = NSMakeRect(frame.origin.x, CGDisplayBounds(CGMainDisplayID()).size.height - CGRectGetMaxY(frame), frame.size.width, frame.size.height);
    [GrifApplication sharedApplication];
    GrifPanel *panel = [[GrifPanel alloc] initWithContentRect:place
                                                    styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                                      backing:NSBackingStoreBuffered
                                                        defer:NO];
    if (panel == nil) return ENOMEM;
    panel->takes_keys = (flags & OVERLAY_FOCUS) != 0;
    panel.title = @"Grif";
    panel.level = NSScreenSaverWindowLevel;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = NO;
    panel.hidesOnDeactivate = NO;
    panel.releasedWhenClosed = NO;
    panel.animationBehavior = NSWindowAnimationBehaviorNone;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary |
                               NSWindowCollectionBehaviorStationary | NSWindowCollectionBehaviorIgnoresCycle;
    // Said outright, or macOS lets clicks through where the overlay is transparent.
    panel.ignoresMouseEvents = (flags & OVERLAY_CLICK_THROUGH) != 0;
    // The capture filter leaves all of Grif out; this is for other recorders.
    if ((flags & OVERLAY_PRIVATE) != 0) panel.sharingType = NSWindowSharingNone;
    GrifOverlay *view = [[GrifOverlay alloc] initWithFrame:NSMakeRect(0, 0, frame.size.width, frame.size.height)];
    view->shell = s;
    view->slot = slot;
    view->scale = g.scale;
    view->inset = NSMakePoint(round((exact.origin.x - frame.origin.x) * g.scale), round((exact.origin.y - frame.origin.y) * g.scale));
    view->corner = NSMakePoint(box.origin.x, box.origin.y);
    view->cursor = NSCursor.arrowCursor;
    panel.contentView = view;
    [panel setFrame:place display:NO];
    s->overlays[slot] = panel;
    return 0;
}

// Creates overlay `slot` at physical desktop pixels; the first drawing shows it. The selector has 0 and
// 3 to 9, one for each display; 1 and 2 are the recording outline and controls.
// `flags`: 1 takes the keyboard focus, 2 lets every click through, 4 stays out of recordings.
uint32_t grif_overlay_open(uint64_t handle, uint32_t slot, int32_t x, int32_t y, int32_t w, int32_t h, uint32_t flags) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        if (slot >= OVERLAYS || w <= 0 || h <= 0 || w > OVERLAY_SIDE_MAX || h > OVERLAY_SIDE_MAX) return EINVAL;
        __block uint32_t error = 0;
        return on_main(^{ error = open_overlay(s, slot, CGRectMake(x, y, w, h), flags); }) ? error : ETIMEDOUT;
    }
}

void grif_overlay_close(uint64_t handle, uint32_t slot) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        if (slot < OVERLAYS) later_on_main(^{ close_overlay(s, slot); });
    }
}

// Replaces the drawing: 11 numbers per shape, as in `Shape`, and the text they point into.
uint32_t grif_overlay_draw(uint64_t handle, uint32_t slot, const int64_t *words, size_t count, const uint8_t *text, size_t text_len) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        if (slot >= OVERLAYS || count % SHAPE_WORDS != 0 || count / SHAPE_WORDS > SHAPES_MAX) return EINVAL;
        const Shape *all = (const Shape *)words;
        for (size_t i = 0; i < count / SHAPE_WORDS; i++) {
            const Shape *n = &all[i];
            const int64_t limit = 1 << 20;
            if (n->x < -limit || n->x > limit || n->y < -limit || n->y > limit || n->w < 0 || n->w > OVERLAY_SIDE_MAX || n->h < 0 ||
                n->h > OVERLAY_SIDE_MAX || n->size < 0 || n->size > 1000 || n->text < 0 || n->text_len < 0 ||
                (uint64_t)n->text + (uint64_t)n->text_len > text_len) {
                return EINVAL;
            }
        }
        NSData *shapes = [NSData dataWithBytes:words length:count * sizeof *words], *block = [NSData dataWithBytes:text length:text_len];
        later_on_main(^{
            GrifPanel *panel = s->overlays[slot];
            if (panel == nil) return;
            [(GrifOverlay *)panel.contentView show:shapes text:block];
            if (panel.visible) return;
            [panel orderFrontRegardless];
            if (panel->takes_keys) {
                [panel makeKeyWindow];
                [panel makeFirstResponder:panel.contentView];
            }
            if (NSPointInRect(NSEvent.mouseLocation, panel.frame)) [((GrifOverlay *)panel.contentView)->cursor set];
        });
        return 0;
    }
}

// 0 arrow, 1 crosshair, 2 hand, 3 move.
void grif_overlay_cursor(uint64_t handle, uint32_t slot, uint32_t cursor) {
    @autoreleasepool {
        GrifShell *s = shell_of(handle);
        if (slot >= OVERLAYS) return;
        later_on_main(^{
            GrifPanel *panel = s->overlays[slot];
            if (panel == nil) return;
            NSCursor *next = cursor == 1 ? NSCursor.crosshairCursor : cursor == 2 ? NSCursor.pointingHandCursor
                           : cursor == 3 ? NSCursor.openHandCursor : NSCursor.arrowCursor;
            ((GrifOverlay *)panel.contentView)->cursor = next;
            if (panel.visible && NSPointInRect(NSEvent.mouseLocation, panel.frame)) [next set];
        });
    }
}

// ---- Windows -----------------------------------------------------------------------------

// `pkg/ui` makes the ordinary windows; these functions finish them. Main thread, unless said.

// pkg/ui takes fonts from files only, so weight `index` of Inter goes to the user's folder for
// temporary files, unless it is there already. Returns the length of its UTF-8 path, or 0.
size_t grif_font_file(uint32_t index, uint8_t *out, size_t len) {
    @autoreleasepool {
        const struct { const uint8_t *data; size_t size; NSString *name; } files[] = {
            {INTER_REGULAR, sizeof INTER_REGULAR, @"inter-regular.ttf"},
            {INTER_MEDIUM, sizeof INTER_MEDIUM, @"inter-medium.ttf"},
            {INTER_SEMIBOLD, sizeof INTER_SEMIBOLD, @"inter-semibold.ttf"}};
        if (index >= sizeof files / sizeof *files) return 0;
        NSString *folder = [NSTemporaryDirectory() stringByAppendingPathComponent:@"Grif"];
        NSString *path = [folder stringByAppendingPathComponent:files[index].name];
        NSData *font = [NSData dataWithBytesNoCopy:(void *)files[index].data length:files[index].size freeWhenDone:NO];
        if (![[NSData dataWithContentsOfFile:path] isEqualToData:font]) {
            [NSFileManager.defaultManager createDirectoryAtPath:folder withIntermediateDirectories:YES attributes:nil error:NULL];
            if (![font writeToFile:path atomically:YES]) return 0;
        }
        return put_text(path, out, len);
    }
}

// 1 when the system is dark. `pkg/ui` fixes the look of its windows, not the application's.
int32_t grif_dark_mode(void) {
    @autoreleasepool {
        NSAppearanceName name = [NSApp.effectiveAppearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]];
        return [name isEqual:NSAppearanceNameDarkAqua];
    }
}

static NSWindow *window_titled(const uint8_t *title, size_t len) {
    NSString *text = string_of(title, len);
    for (NSWindow *window in NSApp.windows) {
        if (![window isKindOfClass:[GrifPanel class]] && (window.styleMask & NSWindowStyleMaskTitled) != 0 && [window.title isEqual:text]) return window;
    }
    return nil;
}

static NSScreen *pointed_screen(void) {
    for (NSScreen *screen in NSScreen.screens) if (NSMouseInRect(NSEvent.mouseLocation, screen.frame, NO)) return screen;
    return NSScreen.mainScreen;
}

// Gives the hidden window `title` a title bar above its `w` x `h` points and a fixed size, and
// puts it on the display under the pointer: in the middle, or bottom right for `corner`. macOS
// shows no window icon. 0 when there is no such window.
int32_t grif_dress(const uint8_t *title, size_t title_len, int32_t w, int32_t h, uint32_t corner, const uint8_t *rgba, size_t rgba_len, uint32_t size) {
    (void)rgba, (void)rgba_len, (void)size;
    @autoreleasepool {
        enum { MARGIN = 24 };
        NSWindow *window = window_titled(title, title_len);
        if (window == nil) return 0;
        window.styleMask &= ~(NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView);
        window.titlebarAppearsTransparent = NO;
        window.titleVisibility = NSWindowTitleVisible;
        window.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace | NSWindowCollectionBehaviorFullScreenAuxiliary;
        [window setContentSize:NSMakeSize(w, h)];
        NSRect room = pointed_screen().visibleFrame;
        NSSize all = window.frame.size;
        NSPoint at = corner != 0 ? NSMakePoint(NSMaxX(room) - all.width - MARGIN, NSMinY(room) + MARGIN)
                                 : NSMakePoint(NSMidX(room) - all.width / 2, NSMidY(room) - all.height / 2);
        // On a display that is too small, the title bar is what has to stay in reach.
        at.x = fmax(NSMinX(room), at.x);
        at.y = fmin(NSMaxY(room) - all.height, at.y);
        [window setFrameOrigin:NSMakePoint(round(at.x), round(at.y))];
        // `pkg/ui` let AppKit take these back when it made its first window.
        answer_system();
        return 1;
    }
}

// An app without a Dock icon stays active after its last window closes, so Grif gives the keyboard
// back itself: to the app in the menu bar, which Grif never takes over.
static void give_back_keyboard(void) {
    // Front to back. Another window of Grif comes first.
    for (NSWindow *window in NSApp.orderedWindows) {
        if ([window isKindOfClass:[GrifPanel class]] || (window.styleMask & NSWindowStyleMaskTitled) == 0 || !window.visible) continue;
        if (NSApp.active && NSApp.keyWindow == nil) [window makeKeyWindow];
        return;
    }
    NSRunningApplication *other = NSWorkspace.sharedWorkspace.menuBarOwningApplication;
    if (!NSApp.active || other == nil || other.processIdentifier == getpid()) return;
    [NSApp yieldActivationToApplication:other];
    [other activateWithOptions:0];
}

// Brings a window to the front, above every other for `above`, with the keyboard.
void grif_front(const uint8_t *title, size_t len, uint32_t above) {
    @autoreleasepool {
        NSWindow *window = window_titled(title, len);
        if (window == nil) return;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            // The window is still there when this comes.
            [NSNotificationCenter.defaultCenter addObserverForName:NSWindowWillCloseNotification object:nil queue:nil usingBlock:^(NSNotification *note) {
                dispatch_async(dispatch_get_main_queue(), ^{ give_back_keyboard(); });
            }];
        });
        if (window.miniaturized) [window deminiaturize:nil];
        window.level = above != 0 ? NSFloatingWindowLevel : NSNormalWindowLevel;
        [NSApp activateIgnoringOtherApps:YES];
        [window makeKeyAndOrderFront:nil];
    }
}

// Keys for the shortcut recorder, which must not act in the window meanwhile.
enum { RECORDED_KEYS = 16, UNKNOWN_KEY = 0xffff };
static struct { uint32_t mods, scan; } recorded[RECORDED_KEYS];
static size_t recorded_count;
static bool keys_watched;

static bool window_has_keyboard(void) {
    return NSApp.active && NSApp.keyWindow != nil && ![NSApp.keyWindow isKindOfClass:[GrifPanel class]];
}

// Whether the event is Grif's and must go no further.
static bool take_key(NSEvent *event) {
    bool pressed = event.type == NSEventTypeKeyDown;
    if ((!pressed && event.type != NSEventTypeFlagsChanged) || !window_has_keyboard()) return false;
    NSEventModifierFlags flags = event.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    if (!keys_watched) {
        // `pkg/ui` would only close a window.
        NSEventModifierFlags held = flags & (NSEventModifierFlagCommand | NSEventModifierFlagOption | NSEventModifierFlagControl | NSEventModifierFlagShift);
        return pressed && held == NSEventModifierFlagCommand &&
               [[event charactersByApplyingModifiers:NSEventModifierFlagCommand] isEqual:@"q"] && tell_launch(true);
    }
    if ((pressed && event.ARepeat) || recorded_count == RECORDED_KEYS) return true;
    uint32_t scan = 0;
    if (pressed) {
        scan = UNKNOWN_KEY;
        for (size_t i = 0; i < sizeof KEYS / sizeof *KEYS; i++) if (KEYS[i].key == event.keyCode) scan = KEYS[i].scan;
    }
    recorded[recorded_count].mods = (flags & NSEventModifierFlagOption ? 1 : 0) | (flags & NSEventModifierFlagControl ? 2 : 0) |
                                    (flags & NSEventModifierFlagShift ? 4 : 0) | (flags & NSEventModifierFlagCommand ? 8 : 0);
    recorded[recorded_count++].scan = scan;
    return true;
}

// Starts or stops taking the keys. Returns 0.
uint32_t grif_keys_watch(uint32_t on) {
    keys_watched = on != 0;
    recorded_count = 0;
    return 0;
}

// The next key: fills `[MOD_* flags held, scan code]`, the code 0 when only the modifiers changed.
// 1 when there is one, 0 for none, -1 when none of the windows has the keyboard.
int32_t grif_keys_next(uint32_t *out, size_t len) {
    if (len < 2) return 0;
    if (recorded_count == 0) return keys_watched && !window_has_keyboard() ? -1 : 0;
    out[0] = recorded[0].mods;
    out[1] = recorded[0].scan;
    recorded_count--;
    memmove(recorded, recorded + 1, recorded_count * sizeof recorded[0]);
    return 1;
}

// The folder dialog. `folder_wait` is there while a caller waits; `folder_lock` guards the two.
static os_unfair_lock folder_lock = OS_UNFAIR_LOCK_INIT;
static dispatch_semaphore_t folder_wait;
static bool folders_over;
// Main thread only.
static NSOpenPanel *folder_panel;

// Asks for a folder, starting in `from`. Not on the main thread: it waits for the answer. 1 with
// the path in `out`, 0 when cancelled, or a negative errno.
int32_t grif_pick_folder(const uint8_t *title, size_t title_len, const uint8_t *from, size_t from_len, uint8_t *out, size_t len, uint32_t *written) {
    @autoreleasepool {
        *written = 0;
        NSString *message = string_of(title, title_len);
        NSURL *start = file_url(from, from_len);
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block NSString *picked = nil;
        os_unfair_lock_lock(&folder_lock);
        bool refused = folders_over || folder_wait != nil;
        if (!refused) folder_wait = done;
        os_unfair_lock_unlock(&folder_lock);
        if (refused) return 0;
        dispatch_async(dispatch_get_main_queue(), ^{
            os_unfair_lock_lock(&folder_lock);
            bool over = folders_over;
            os_unfair_lock_unlock(&folder_lock);
            if (over) return;
            folder_panel = [NSOpenPanel openPanel];
            folder_panel.canChooseFiles = NO;
            folder_panel.canChooseDirectories = YES;
            folder_panel.canCreateDirectories = YES;
            folder_panel.message = message;
            folder_panel.directoryURL = start;
            void (^answer)(NSModalResponse) = ^(NSModalResponse response) {
                if (response == NSModalResponseOK) picked = folder_panel.URL.path;
                folder_panel = nil;
                dispatch_semaphore_signal(done);
            };
            // Never `runModal`: inside a block it would hold up the main queue, and recording with it.
            if (window_has_keyboard()) [folder_panel beginSheetModalForWindow:NSApp.keyWindow completionHandler:answer];
            else [folder_panel beginWithCompletionHandler:answer];
        });
        dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
        os_unfair_lock_lock(&folder_lock);
        folder_wait = nil;
        bool over = folders_over;
        os_unfair_lock_unlock(&folder_lock);
        if (over || picked == nil) return 0;
        *written = (uint32_t)put_text(picked, out, len);
        return *written != 0 ? 1 : -ENAMETOOLONG;
    }
}

// Cancels the folder dialog, and every later one. Returns 1 while one may still be there: never,
// for its caller goes on without the main thread.
uint32_t grif_cancel_dialog(void) {
    @autoreleasepool {
        os_unfair_lock_lock(&folder_lock);
        folders_over = true;
        dispatch_semaphore_t waiting = folder_wait;
        os_unfair_lock_unlock(&folder_lock);
        [folder_panel cancel:nil];
        if (waiting != nil) dispatch_semaphore_signal(waiting);
        return 0;
    }
}

// ---- Recordings in Finder -----------------------------------------------------------------

// The errno behind a Foundation error, or `EIO`.
static int32_t errno_of(NSError *error) {
    for (NSError *e = error; e != nil; e = e.userInfo[NSUnderlyingErrorKey]) {
        if ([e.domain isEqual:NSPOSIXErrorDomain]) return (int32_t)e.code;
        if ([e.domain isEqual:NSCocoaErrorDomain] && e.code == NSFeatureUnsupportedError) return ENOTSUP;
    }
    return EIO;
}

// Shows a file selected in Finder. Returns 0 or an errno.
uint32_t grif_reveal(const uint8_t *path, size_t len) {
    @autoreleasepool {
        NSURL *url = file_url(path, len);
        if (url == nil) return EINVAL;
        if (![url checkResourceIsReachableAndReturnError:NULL]) return ENOENT;
        [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[url]];
        return 0;
    }
}

// Moves a file to the Trash; never deletes it. Returns 0 or a negative errno.
int32_t grif_recycle(const uint8_t *path, size_t len) {
    @autoreleasepool {
        NSURL *url = file_url(path, len);
        NSError *error = nil;
        if (url == nil) return -EINVAL;
        return [NSFileManager.defaultManager trashItemAtURL:url resultingItemURL:NULL error:&error] ? 0 : -errno_of(error);
    }
}

@interface GrifDrag : NSObject <NSDraggingSource> {
  @public
    bool over;
}
@end
@implementation GrifDrag
- (NSDragOperation)draggingSession:(NSDraggingSession *)session sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    return NSDragOperationCopy;
}
- (void)draggingSession:(NSDraggingSession *)session endedAtPoint:(NSPoint)point operation:(NSDragOperation)operation {
    over = true;
}
@end

// Drags the file until the button is released. Call on the main thread while the left button is
// down in one of the windows; cancelling is a normal outcome. Returns 0 or a negative errno.
int32_t grif_drag_file(const uint8_t *path, size_t len) {
    @autoreleasepool {
        enum { ICON = 64 };
        NSURL *url = file_url(path, len);
        NSWindow *window = NSApp.keyWindow;
        if (url == nil) return -EINVAL;
        if (window == nil || (NSEvent.pressedMouseButtons & 1) == 0) return 0;
        NSPoint at = window.mouseLocationOutsideOfEventStream;
        NSEvent *(^mouse)(NSEventType, NSPoint) = ^(NSEventType type, NSPoint where) {
            return [NSEvent mouseEventWithType:type location:where modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                                  windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:0];
        };
        NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:url];
        NSPoint in_view = [window.contentView convertPoint:at fromView:nil];
        [item setDraggingFrame:NSMakeRect(in_view.x - ICON / 2, in_view.y - ICON / 2, ICON, ICON) contents:[NSWorkspace.sharedWorkspace iconForFile:url.path]];
        GrifDrag *source = [GrifDrag new];
        if ([window.contentView beginDraggingSessionWithItems:@[item] event:mouse(NSEventTypeLeftMouseDragged, at) source:source] == nil) return -EIO;
        // The session runs in the event loop. It always ends once the button is up; the count only
        // keeps Grif from hanging on a session that macOS lost.
        for (int released = 0; !source->over && released < 40;) {
            NSEvent *event = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate dateWithTimeIntervalSinceNow:0.05] inMode:NSEventTrackingRunLoopMode dequeue:YES];
            if (event != nil) [NSApp sendEvent:event];
            if ((NSEvent.pressedMouseButtons & 1) == 0) released++;
        }
        // The session took the release that `pkg/ui` waits for.
        [NSApp postEvent:mouse(NSEventTypeLeftMouseUp, window.mouseLocationOutsideOfEventStream) atStart:NO];
        return 0;
    }
}

// What a copy or drag would offer: the number of files and the first one's path. Lets tests check
// it without touching the clipboard.
int32_t grif_offered_file(const uint8_t *path, size_t path_len, uint8_t *out, size_t len, uint32_t *count, uint32_t *written) {
    @autoreleasepool {
        *count = 0;
        *written = 0;
        NSURL *url = file_url(path, path_len);
        if (url == nil) return -EINVAL;
        NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
        [board writeObjects:@[url]];
        NSArray<NSURL *> *found = [board readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey: @YES}];
        *count = (uint32_t)found.count;
        // AppKit takes accents apart, as in "a" and "~"; to the file system both names are the same.
        if (found.count != 0) *written = (uint32_t)put_text(found[0].path.precomposedStringWithCanonicalMapping, out, len);
        [board releaseGlobally];
        return 0;
    }
}

// ---- Input for the demo effects ----------------------------------------------------------

// Observes a recording, never changes input. Only presses, wheel turns and Command+C, V or Z with
// the pointer inside the area are kept. Presses and turns come from AppKit, which reports those
// meant for other apps, so never the ones on Grif's own controls.

enum { WATCH_CLICKS = 1, WATCH_WHEEL = 2, WATCH_SHORTCUTS = 4 };
enum { INPUT_LEFT = 1, INPUT_RIGHT = 2, INPUT_WHEEL_V = 3, INPUT_WHEEL_H = 4, INPUT_SHORTCUT = 5 };
enum { INPUT_QUEUE = 16, INPUT_DATA = 4, SHORTCUT_POLL_MS = 15, LETTERS = 3 };

@interface GrifInput : NSObject {
  @public
    int32_t x, y, w, h;
    id monitor;
    dispatch_queue_t poll;
    dispatch_source_t timer;
    // The keys of "C", "V" and "Z" in the keyboard's layout.
    CGKeyCode letters[LETTERS];
    int32_t previous;
    os_unfair_lock lock;
    // Kind, x and y in the area, then a wheel delta or the letter.
    int32_t queue[INPUT_QUEUE][INPUT_DATA];
    size_t head, queued;
}
@end
@implementation GrifInput
@end

static void input_push(GrifInput *i, int32_t kind, CGPoint point, int32_t value) {
    int32_t at[2];
    if (!desktop_place(point, at) || at[0] < i->x || at[1] < i->y || at[0] >= i->x + i->w || at[1] >= i->y + i->h) return;
    os_unfair_lock_lock(&i->lock);
    int32_t *last = i->queued == 0 ? NULL : i->queue[(i->head + i->queued - 1) % INPUT_QUEUE];
    // A trackpad turns many times for each frame, and only the latest one is drawn.
    bool again = last != NULL && last[0] == kind && (kind == INPUT_WHEEL_V || kind == INPUT_WHEEL_H);
    int32_t *slot = again ? last : i->queued < INPUT_QUEUE ? i->queue[(i->head + i->queued++) % INPUT_QUEUE] : NULL;
    if (slot != NULL) memcpy(slot, (int32_t[INPUT_DATA]){kind, at[0] - i->x, at[1] - i->y, value}, sizeof i->queue[0]);
    os_unfair_lock_unlock(&i->lock);
}

static void input_mouse(GrifInput *i, NSEvent *event) {
    CGEventRef raw = event.CGEvent;
    if (i == nil || raw == NULL) return;
    CGPoint at = CGEventGetLocation(raw);
    if (event.type != NSEventTypeScrollWheel) {
        bool right = event.type == NSEventTypeRightMouseDown || (event.modifierFlags & NSEventModifierFlagControl) != 0;
        input_push(i, right ? INPUT_RIGHT : INPUT_LEFT, at, 0);
        return;
    }
    // After the fingers left the trackpad nobody is scrolling, although the page still moves.
    if (event.momentumPhase != NSEventPhaseNone) return;
    double across = event.scrollingDeltaX, down = event.scrollingDeltaY;
    if (across == 0 && down == 0) return;
    // As on Windows: positive is up and right. macOS tells where the page goes, which is the opposite.
    if (fabs(across) > fabs(down)) input_push(i, INPUT_WHEEL_H, at, across < 0 ? 1 : -1);
    else input_push(i, INPUT_WHEEL_V, at, down > 0 ? 1 : -1);
}

// The letter of the shortcut being held, 0 for none, or -1 when the window under the pointer is not
// the active app's. Without Command alone no letter is ever asked for.
static int32_t input_shortcut(const GrifInput *i, CGPoint *at) {
    const CGEventSourceStateID session = kCGEventSourceStateCombinedSessionState;
    CGEventFlags keys = kCGEventFlagMaskCommand | kCGEventFlagMaskControl | kCGEventFlagMaskAlternate | kCGEventFlagMaskShift;
    if ((CGEventSourceFlagsState(session) & keys) != kCGEventFlagMaskCommand) return 0;
    int32_t found = 0;
    for (size_t k = 0; k < LETTERS; k++) {
        if (!CGEventSourceKeyState(session, i->letters[k])) continue;
        if (found != 0) return 0;
        found = "CVZ"[k];
    }
    CGRect frame;
    if (found == 0) return 0;
    if (!pointer_place(at)) return -1;
    pid_t under = window_under(*at, &frame);
    return under != 0 && under == NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier ? found : -1;
}

// Finds the shortcut letters. Keyboard layouts belong to the main thread.
static void find_letters(CGKeyCode *letters) {
    static const CGKeyCode USUAL[LETTERS] = {kVK_ANSI_C, kVK_ANSI_V, kVK_ANSI_Z};
    memcpy(letters, USUAL, sizeof USUAL);
    for (CGKeyCode key = 0; key < 128; key++) {
        CGEventRef raw = CGEventCreateKeyboardEvent(NULL, key, true);
        if (raw == NULL) return;
        NSEvent *press = [NSEvent eventWithCGEvent:raw];
        // Modifier keys make another kind of event, which raises an exception when asked for text.
        NSString *typed = press.type == NSEventTypeKeyDown ? [press charactersByApplyingModifiers:NSEventModifierFlagCommand] : nil;
        CFRelease(raw);
        for (size_t k = 0; k < LETTERS; k++) if (typed.length == 1 && [typed characterAtIndex:0] == "cvz"[k]) letters[k] = key;
    }
}

// Observes the desktop area `x, y, w, h` for the WATCH_* flags. Returns 0 or an errno.
uint32_t grif_input_start(int32_t x, int32_t y, int32_t w, int32_t h, uint32_t flags, uint64_t *out) {
    @autoreleasepool {
        *out = 0;
        GrifInput *i = [GrifInput new];
        i->x = x;
        i->y = y;
        i->w = w;
        i->h = h;
        i->lock = OS_UNFAIR_LOCK_INIT;
        NSEventMask mask = ((flags & WATCH_CLICKS) != 0 ? NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown : 0) |
                           ((flags & WATCH_WHEEL) != 0 ? NSEventMaskScrollWheel : 0);
        bool shortcuts = (flags & WATCH_SHORTCUTS) != 0;
        __weak GrifInput *seen = i;
        bool ran = on_main(^{
            if (mask != 0) i->monitor = [NSEvent addGlobalMonitorForEventsMatchingMask:mask handler:^(NSEvent *event) { input_mouse(seen, event); }];
            if (shortcuts) find_letters(i->letters);
        });
        if (!ran) return ETIMEDOUT;
        if (mask != 0 && i->monitor == nil) return EIO;
        if (shortcuts) {
            // Starts unknown, so a shortcut already held is not shown.
            i->previous = -1;
            i->poll = dispatch_queue_create("grif.shortcuts", dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0));
            i->timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, i->poll);
            dispatch_source_set_timer(i->timer, DISPATCH_TIME_NOW, SHORTCUT_POLL_MS * NSEC_PER_MSEC, 2 * NSEC_PER_MSEC);
            dispatch_source_set_event_handler(i->timer, ^{
                @autoreleasepool {
                    GrifInput *now = seen;
                    CGPoint at = CGPointZero;
                    if (now == nil) return;
                    int32_t key = input_shortcut(now, &at);
                    if (key > 0 && now->previous >= 0 && key != now->previous) input_push(now, INPUT_SHORTCUT, at, key);
                    now->previous = key;
                }
            });
            dispatch_activate(i->timer);
        }
        *out = (uint64_t)(uintptr_t)CFBridgingRetain(i);
        return 0;
    }
}

// Takes the oldest event as `[kind, x, y, value]`; 0 when there is none. Never waits.
int32_t grif_input_next(uint64_t handle, int32_t *out, size_t len) {
    GrifInput *i = (__bridge GrifInput *)(void *)(uintptr_t)handle;
    if (i == nil || len < INPUT_DATA) return 0;
    os_unfair_lock_lock(&i->lock);
    bool any = i->queued > 0;
    if (any) {
        memcpy(out, i->queue[i->head], sizeof i->queue[0]);
        i->head = (i->head + 1) % INPUT_QUEUE;
        i->queued--;
    }
    os_unfair_lock_unlock(&i->lock);
    return any;
}

void grif_input_stop(uint64_t handle) {
    if (handle == 0) return;
    @autoreleasepool {
        GrifInput *i = CFBridgingRelease((void *)(uintptr_t)handle);
        if (i->timer != nil) dispatch_source_cancel(i->timer);
        id monitor = i->monitor;
        if (monitor != nil) later_on_main(^{ [NSEvent removeMonitor:monitor]; });
    }
}

// ---- Process -----------------------------------------------------------------------------

size_t grif_exe_path(uint8_t *out, size_t len) {
    @autoreleasepool {
        return put_text(NSBundle.mainBundle.executablePath, out, len);
    }
}

// Only Windows opens a console for a program.
void grif_drop_own_console(void) {}

#define INSTANCE_PORT CFSTR("Grif-04A7CE51-5B33-4468-B1F8-CF891D0C272B")
enum { LAUNCH_HEARD = 0x47 };

// The message port releases the answer.
static CFDataRef launch_told(CFMessagePortRef port, SInt32 quit, CFDataRef data, void *info) CF_RETURNS_RETAINED {
    uint8_t answer = tell_launch(quit != 0) ? LAUNCH_HEARD : 0;
    return CFDataCreate(NULL, &answer, 1);
}

// Makes this process the only Grif of the login session: 1 when it is. Otherwise the running one
// was told about this launch (`quit`: that it should end) and 0 comes back. A running copy that
// does not answer within five seconds is passed over. Call it once, from the main thread.
int32_t grif_claim_instance(uint32_t quit) {
    @autoreleasepool {
        // A replacement launched via Launch Services must not forward its launch
        // to the instance that just installed it and is still closing.
        const char *parent = getenv("GRIF_UPDATE_PARENT");
        if (parent != NULL) {
            pid_t previous = (pid_t)strtol(parent, NULL, 10);
            unsetenv("GRIF_UPDATE_PARENT");
            for (int i = 0; i < 300 && previous > 1 && kill(previous, 0) == 0; ++i) usleep(50000);
        }
        int64_t deadline = grif_ticks() + 5 * 10000000ll;
        do {
            CFMessagePortRef running = CFMessagePortCreateRemote(NULL, INSTANCE_PORT);
            // The system takes the name back when the process ends.
            CFMessagePortRef own = running == NULL ? CFMessagePortCreateLocal(NULL, INSTANCE_PORT, launch_told, NULL, NULL) : NULL;
            if (own != NULL) {
                CFRunLoopSourceRef source = CFMessagePortCreateRunLoopSource(NULL, own, 0);
                CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
                CFRelease(source);
                return 1;
            }
            CFDataRef answer = NULL;
            SInt32 sent = running == NULL ? kCFMessagePortIsInvalid : CFMessagePortSendRequest(running, quit != 0, NULL, 1, 1, kCFRunLoopDefaultMode, &answer);
            bool heard = sent == kCFMessagePortSuccess && answer != NULL && CFDataGetLength(answer) == 1 && CFDataGetBytePtr(answer)[0] == LAUNCH_HEARD;
            if (answer != NULL) CFRelease(answer);
            if (running != NULL) CFRelease(running);
            if (heard) return 0;
            usleep(50000);
        } while (grif_ticks() < deadline);
        return 1;
    }
}

// Opening at login. macOS keeps one entry for the app itself, which the user can turn off in
// System Settings as well, so the key, name and command that Windows needs do not count.
int32_t grif_run_exists(const uint8_t *key, size_t key_len, const uint8_t *name, size_t name_len) {
    (void)key, (void)key_len, (void)name, (void)name_len;
    @autoreleasepool {
        return NSBundle.mainBundle.bundleIdentifier != nil && SMAppService.mainAppService.status == SMAppServiceStatusEnabled;
    }
}

// Returns 0 or an errno: `ENOTSUP` outside an app bundle, `EPERM` when the user turned it off in
// System Settings, where only they can turn it on again.
uint32_t grif_run_set(const uint8_t *key, size_t key_len, const uint8_t *name, size_t name_len, const uint8_t *command, size_t command_len) {
    (void)key, (void)key_len, (void)name, (void)name_len, (void)command, (void)command_len;
    @autoreleasepool {
        if (NSBundle.mainBundle.bundleIdentifier == nil) return ENOTSUP;
        SMAppService *app = SMAppService.mainAppService;
        NSError *error = nil;
        if (app.status == SMAppServiceStatusEnabled) return 0;
        bool added = [app registerAndReturnError:&error];
        if (app.status == SMAppServiceStatusRequiresApproval) return EPERM;
        return added ? 0 : (uint32_t)errno_of(error);
    }
}

uint32_t grif_run_delete(const uint8_t *key, size_t key_len, const uint8_t *name, size_t name_len) {
    (void)key, (void)key_len, (void)name, (void)name_len;
    @autoreleasepool {
        NSError *error = nil;
        SMAppService *app = SMAppService.mainAppService;
        if (NSBundle.mainBundle.bundleIdentifier == nil || app.status != SMAppServiceStatusEnabled) return 0;
        return [app unregisterAndReturnError:&error] ? 0 : (uint32_t)errno_of(error);
    }
}

uint32_t grif_run_drop_empty(const uint8_t *key, size_t key_len) {
    (void)key, (void)key_len;
    return 0;
}

#include "grif_http_mac.inc"
#include "grif_update_mac.inc"
