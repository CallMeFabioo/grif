// The macOS side of the ports in `src/native.blood`. So far it has only what `--record-region`
// needs: a program that uses another function does not link.
//
// Desktop coordinates are pixels: a display's origin and size in points times its own scale.
#import <AppKit/AppKit.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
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
