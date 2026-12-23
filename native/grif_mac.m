// The macOS side of the ports in `src/native.blood`. So far it has what `--record-region`
// needs, and the menu bar icon: a program that uses another function does not link.
//
// Desktop coordinates are pixels: a display's origin and size in points times its own scale.
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <UserNotifications/UserNotifications.h>
#include <errno.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

enum { WAIT_SECONDS = 10, ERROR_UNKNOWN = -1 };

// ---- Desktop -----------------------------------------------------------------------------

void grif_enable_dpi_awareness(void) {}

typedef struct { int32_t x, y, w, h; double scale; } Geometry;

static bool display_geometry(CGDirectDisplayID id, Geometry *out) {
    CGDisplayModeRef mode = CGDisplayCopyDisplayMode(id);
    if (mode == NULL) return false;
    size_t points = CGDisplayModeGetWidth(mode), pixels = CGDisplayModeGetPixelWidth(mode);
    CGDisplayModeRelease(mode);
    CGRect r = CGDisplayBounds(id);
    if (points == 0 || CGRectIsEmpty(r)) return false;
    double s = (double)pixels / (double)points;
    *out = (Geometry){(int32_t)lround(r.origin.x * s), (int32_t)lround(r.origin.y * s),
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

// Fills `[x, y]` in desktop pixels; 0 when macOS does not tell.
int32_t grif_cursor(int32_t *out, size_t len) {
    CGEventRef event = CGEventCreate(NULL);
    if (event == NULL) return 0;
    CGPoint p = CGEventGetLocation(event);
    CFRelease(event);
    CGDirectDisplayID id;
    uint32_t n = 0;
    Geometry g;
    if (len < 2 || CGGetDisplaysWithPoint(p, 1, &id, &n) != kCGErrorSuccess || n == 0 || !display_geometry(id, &g)) return 0;
    out[0] = (int32_t)floor(p.x * g.scale);
    out[1] = (int32_t)floor(p.y * g.scale);
    return 1;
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

// Demo effects have no macOS observer yet: refuse, so that they never start without observing.
uint32_t grif_input_start(int32_t x, int32_t y, int32_t w, int32_t h, uint32_t flags, uint64_t *out) {
    (void)x, (void)y, (void)w, (void)h, (void)flags;
    *out = 0;
    return ENOTSUP;
}
int32_t grif_input_next(uint64_t handle, int32_t *out, size_t len) {
    (void)handle, (void)out, (void)len;
    return 0;
}
void grif_input_stop(uint64_t handle) { (void)handle; }

// ---- Menu bar icon and shortcuts ---------------------------------------------------------

// AppKit and the Carbon hotkeys belong to the main thread, which `ui_task` keeps running; Grif's
// app task calls from another. Only what needs an answer waits for the main thread. What the user
// does is queued for `grif_shell_next`.

enum { SHELL_MENU = 2, SHELL_HOTKEY = 3, SHELL_NOTICE = 6 };
enum { MENU_ACTION = 0, MENU_DISABLED = 1, MENU_SEPARATOR = 2 };
enum { SHELL_ID_CAP = 64, SHELL_QUEUE = 64, SHELL_DATA = 5, ICON_POINTS = 18 };
// What `Tray.register` expects from every system, with Windows' numbers.
enum { HOTKEY_NO_KEY = 1168, HOTKEY_TAKEN = 1409 };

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

// `pkg/ui` asks for a Dock icon when its first window opens. Grif lives in the menu bar only.
@interface GrifApplication : NSApplication
@end

@implementation GrifApplication
- (BOOL)setActivationPolicy:(NSApplicationActivationPolicy)policy {
    return policy != NSApplicationActivationPolicyRegular && [super setActivationPolicy:policy];
}
@end

@interface GrifMenuItem : NSObject {
  @public
    uint32_t kind;
    NSData *name;
    NSString *label;
}
@end
@implementation GrifMenuItem
@end

@interface GrifShell : NSObject <NSMenuDelegate, UNUserNotificationCenterDelegate> {
  @public
    // Main thread only.
    NSStatusItem *item;
    EventHandlerRef handler;
    NSMutableDictionary<NSNumber *, NSValue *> *hotkeys;
    OSType signature;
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
    if (s->queued < SHELL_QUEUE) s->queue[(s->head + s->queued++) % SHELL_QUEUE] = event;
    [s->lock signal];
    [s->lock unlock];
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
    s->item = [NSStatusBar.systemStatusBar statusItemWithLength:NSSquareStatusItemLength];
    s->item.button.image = image;
    s->item.button.toolTip = tip;
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    menu.delegate = s;
    s->item.menu = menu;
    atomic_store(&s->shown, s->item.button != nil);
}

static void close_shell(GrifShell *s) {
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
// (`info` gets its id), 6 notice clicked.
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
