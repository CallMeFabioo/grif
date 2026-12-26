// HTTPS transport for the blocking HttpSys port. NSURLSession calls the delegate on its own
// serial queue; the delegate and reader exchange bytes through a fixed-size ring buffer.
enum { GRIF_HTTP_REQUEST_TIMEOUT_SECONDS = 30, GRIF_HTTP_RESOURCE_TIMEOUT_SECONDS = 900 };
#define GRIF_HTTP_BUFFER_CAPACITY (256u * 1024u)

// Blood has already split the URL. Keep percent escapes in paths and signed queries intact.
static bool update_url_allowed(NSURL *url) {
    return [url.scheme caseInsensitiveCompare:@"https"] == NSOrderedSame &&
        url.host.length && !url.user && !url.password && !url.fragment;
}

static uint32_t grif_http_network_error(NSError *error) {
    if (![error.domain isEqualToString:NSURLErrorDomain]) return EIO;
    switch (error.code) {
        case NSURLErrorTimedOut: return ETIMEDOUT;
        case NSURLErrorCancelled: return ECANCELED;
        case NSURLErrorCannotFindHost:
        case NSURLErrorDNSLookupFailed: return EHOSTUNREACH;
        case NSURLErrorCannotConnectToHost: return ECONNREFUSED;
        case NSURLErrorNetworkConnectionLost: return ECONNRESET;
        case NSURLErrorNotConnectedToInternet: return ENETDOWN;
        case NSURLErrorSecureConnectionFailed:
        case NSURLErrorServerCertificateHasBadDate:
        case NSURLErrorServerCertificateUntrusted:
        case NSURLErrorServerCertificateHasUnknownRoot:
        case NSURLErrorServerCertificateNotYetValid: return EACCES;
        default: return EIO;
    }
}

@interface GrifHttpMac : NSObject <NSURLSessionDataDelegate, NSURLSessionTaskDelegate>
- (instancetype)initWithRequest:(NSURLRequest *)request agent:(NSString *)agent;
- (bool)waitForResponseUntil:(NSDate *)deadline;
- (void)cancelAndClose;
- (uint32_t)readInto:(uint8_t *)out length:(size_t)len count:(uint32_t *)read;
@property(nonatomic, readonly) uint32_t status;
@property(nonatomic, readonly) int64_t length;
@property(nonatomic, readonly) uint32_t failure;
@end

@implementation GrifHttpMac {
    NSCondition *_condition;
    NSOperationQueue *_delegate_queue;
    NSURLSession *_session;
    NSURLSessionDataTask *_task;
    NSString *_agent;
    uint8_t *_buffer;
    size_t _head;
    size_t _queued;
    uint32_t _status;
    int64_t _length;
    uint32_t _failure;
    bool _response_ready;
    bool _done;
    bool _closed;
}

- (instancetype)initWithRequest:(NSURLRequest *)request agent:(NSString *)agent {
    self = [super init];
    if (self == nil) return nil;
    _condition = [NSCondition new];
    _buffer = malloc(GRIF_HTTP_BUFFER_CAPACITY);
    if (_buffer == NULL) return nil;
    _agent = [agent copy];

    NSURLSessionConfiguration *configuration = [NSURLSessionConfiguration ephemeralSessionConfiguration];
    configuration.HTTPCookieStorage = nil;
    configuration.URLCredentialStorage = nil;
    configuration.URLCache = nil;
    configuration.requestCachePolicy = NSURLRequestReloadIgnoringLocalCacheData;
    configuration.HTTPShouldSetCookies = NO;
    configuration.timeoutIntervalForRequest = GRIF_HTTP_REQUEST_TIMEOUT_SECONDS;
    configuration.timeoutIntervalForResource = GRIF_HTTP_RESOURCE_TIMEOUT_SECONDS;

    _delegate_queue = [NSOperationQueue new];
    _delegate_queue.name = @"com.callmefabioo.Grif.http";
    _delegate_queue.maxConcurrentOperationCount = 1;
    _session = [NSURLSession sessionWithConfiguration:configuration delegate:self delegateQueue:_delegate_queue];
    _task = [_session dataTaskWithRequest:request];
    if (_task == nil) {
        [_session invalidateAndCancel];
        _session = nil;
        return nil;
    }
    [_task resume];
    return self;
}

- (void)dealloc {
    free(_buffer);
}

- (uint32_t)status {
    [_condition lock];
    uint32_t value = _status;
    [_condition unlock];
    return value;
}

- (int64_t)length {
    [_condition lock];
    int64_t value = _length;
    [_condition unlock];
    return value;
}

- (uint32_t)failure {
    [_condition lock];
    uint32_t value = _failure;
    [_condition unlock];
    return value;
}

- (bool)waitForResponseUntil:(NSDate *)deadline {
    [_condition lock];
    while (!_response_ready && !_done && !_closed) {
        if (![_condition waitUntilDate:deadline]) {
            if (!_response_ready && !_done && !_closed && _failure == 0) {
                _failure = ETIMEDOUT;
                _done = true;
                [_condition broadcast];
            }
            break;
        }
    }
    if (!_response_ready && _failure == 0) _failure = _closed ? ECANCELED : EPROTO;
    bool ok = _response_ready && _failure == 0 && !_closed;
    [_condition unlock];
    return ok;
}

- (void)failWithCode:(uint32_t)code {
    [_condition lock];
    if (!_closed && _failure == 0) _failure = code == 0 ? EIO : code;
    _done = true;
    [_condition broadcast];
    [_condition unlock];
}

- (void)cancelAndClose {
    [_condition lock];
    _closed = true;
    NSURLSession *session = _session;
    NSURLSessionDataTask *task = _task;
    _session = nil;
    _task = nil;
    [_condition broadcast];
    [_condition unlock];
    [task cancel];
    [session invalidateAndCancel];
}

- (uint32_t)readInto:(uint8_t *)out length:(size_t)len count:(uint32_t *)read {
    *read = 0;
    if (len == 0) return 0;
    [_condition lock];
    while (_queued == 0 && !_done && !_closed) [_condition wait];
    if (_closed) {
        [_condition unlock];
        return ECANCELED;
    }
    if (_queued == 0) {
        uint32_t error = _failure;
        [_condition unlock];
        return error;
    }

    size_t amount = len;
    if (amount > _queued) amount = _queued;
    if (amount > UINT32_MAX) amount = UINT32_MAX;
    size_t first = GRIF_HTTP_BUFFER_CAPACITY - _head;
    if (first > amount) first = amount;
    memcpy(out, _buffer + _head, first);
    size_t second = amount - first;
    if (second != 0) memcpy(out + first, _buffer, second);
    _head = (_head + amount) % GRIF_HTTP_BUFFER_CAPACITY;
    _queued -= amount;
    *read = (uint32_t)amount;
    [_condition broadcast];
    [_condition unlock];
    return 0;
}

- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task
 didReceiveResponse:(NSURLResponse *)response completionHandler:(void (^)(NSURLSessionResponseDisposition))completionHandler {
    if (![response isKindOfClass:NSHTTPURLResponse.class]) {
        [self failWithCode:EPROTO];
        completionHandler(NSURLSessionResponseCancel);
        return;
    }
    NSHTTPURLResponse *http = (NSHTTPURLResponse *)response;
    [_condition lock];
    if (!_closed) {
        NSInteger code = http.statusCode;
        if (code < 0 || (uint64_t)code > UINT32_MAX) {
            _failure = EPROTO;
            _done = true;
        } else {
            _status = (uint32_t)code;
            long long expected = http.expectedContentLength;
            _length = expected < 0 ? -1 : (int64_t)expected;
            _response_ready = true;
        }
    }
    [_condition broadcast];
    bool accept = !_closed && _failure == 0;
    [_condition unlock];
    completionHandler(accept ? NSURLSessionResponseAllow : NSURLSessionResponseCancel);
}

- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task didReceiveData:(NSData *)data {
    const uint8_t *bytes = data.bytes;
    size_t offset = 0;
    while (offset < data.length) {
        [_condition lock];
        while (_queued == GRIF_HTTP_BUFFER_CAPACITY && !_closed && _failure == 0) [_condition wait];
        if (_closed || _failure != 0) {
            [_condition unlock];
            return;
        }
        size_t tail = (_head + _queued) % GRIF_HTTP_BUFFER_CAPACITY;
        size_t room = GRIF_HTTP_BUFFER_CAPACITY - _queued;
        size_t contiguous = GRIF_HTTP_BUFFER_CAPACITY - tail;
        size_t amount = data.length - offset;
        if (amount > room) amount = room;
        if (amount > contiguous) amount = contiguous;
        memcpy(_buffer + tail, bytes + offset, amount);
        _queued += amount;
        offset += amount;
        [_condition broadcast];
        [_condition unlock];
    }
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest *))completionHandler {
    if (!update_url_allowed(request.URL)) {
        [self failWithCode:EPROTO];
        completionHandler(nil);
        return;
    }
    NSMutableURLRequest *redirect = [request mutableCopy];
    if ([redirect valueForHTTPHeaderField:@"User-Agent"] == nil && _agent.length != 0) {
        [redirect setValue:_agent forHTTPHeaderField:@"User-Agent"];
    }
    completionHandler(redirect);
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 didReceiveChallenge:(NSURLAuthenticationChallenge *)challenge
 completionHandler:(void (^)(NSURLSessionAuthChallengeDisposition, NSURLCredential *))completionHandler {
    if ([challenge.protectionSpace.authenticationMethod isEqualToString:NSURLAuthenticationMethodServerTrust]) {
        completionHandler(NSURLSessionAuthChallengePerformDefaultHandling, nil);
    } else {
        completionHandler(NSURLSessionAuthChallengeCancelAuthenticationChallenge, nil);
    }
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task didCompleteWithError:(NSError *)error {
    [_condition lock];
    if (!_closed) {
        if (_failure == 0 && error != nil) _failure = grif_http_network_error(error);
        if (_failure == 0 && !_response_ready) _failure = EPROTO;
        _done = true;
    }
    [_condition broadcast];
    [_condition unlock];
}

@end

// Returns 0 on a completed HTTP response. The caller reads bytes through `grif_http_read` and
// releases the handle with `grif_http_close`.
uint32_t grif_http_get(const uint8_t *host, size_t host_len, uint16_t port, const uint8_t *path, size_t path_len,
                       const uint8_t *agent, size_t agent_len, uint64_t *out, uint32_t *status, int64_t *length) {
    @autoreleasepool {
        *out = 0;
        *status = 0;
        *length = -1;
        NSString *server = string_of(host, host_len);
        NSString *resource = string_of(path, path_len);
        NSString *user_agent = string_of(agent, agent_len);
        if (!server.length || ![resource hasPrefix:@"/"] || !user_agent.length || !port) return EINVAL;
        NSString *address = [NSString stringWithFormat:@"https://%@:%u%@", server, port, resource];
        NSURL *url = [NSURL URLWithString:address encodingInvalidCharacters:NO];
        if (!update_url_allowed(url) || [url.host caseInsensitiveCompare:server] != NSOrderedSame) return EINVAL;
        NSMutableURLRequest *request = [NSMutableURLRequest requestWithURL:url
                                                               cachePolicy:NSURLRequestReloadIgnoringLocalCacheData
                                                           timeoutInterval:GRIF_HTTP_REQUEST_TIMEOUT_SECONDS];
        request.HTTPMethod = @"GET";
        request.HTTPShouldHandleCookies = NO;
        [request setValue:user_agent forHTTPHeaderField:@"User-Agent"];

        GrifHttpMac *http = [[GrifHttpMac alloc] initWithRequest:request agent:user_agent];
        if (http == nil) return ENOMEM;
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:GRIF_HTTP_REQUEST_TIMEOUT_SECONDS];
        if (![http waitForResponseUntil:deadline]) {
            uint32_t error = http.failure;
            [http cancelAndClose];
            return error == 0 ? EIO : error;
        }
        *status = http.status;
        *length = http.length;
        *out = (uint64_t)(uintptr_t)(__bridge_retained void *)http;
        return 0;
    }
}

// Blocks for the next body bytes, EOF or transport error. The queue between NSURLSession and
// this reader is capped at 256 KiB, regardless of response size.
uint32_t grif_http_read(uint64_t handle, uint8_t *out, size_t len, uint32_t *read) {
    if (read == NULL) return EINVAL;
    *read = 0;
    if (handle == 0 || (len != 0 && out == NULL)) return EINVAL;
    GrifHttpMac *http = (__bridge GrifHttpMac *)(void *)(uintptr_t)handle;
    return [http readInto:out length:len count:read];
}

void grif_http_close(uint64_t handle) {
    if (handle == 0) return;
    @autoreleasepool {
        GrifHttpMac *http = (__bridge_transfer GrifHttpMac *)(void *)(uintptr_t)handle;
        [http cancelAndClose];
    }
}
