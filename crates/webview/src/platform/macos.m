#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <QuartzCore/QuartzCore.h>
#import <CommonCrypto/CommonCrypto.h>
#import <objc/message.h>
#include <stdlib.h>
#include <string.h>
#import "recording.h"

// Optional WebKit interfaces on macOS. Keep unrelated capture flags when muting output.
@protocol OmappInspector
- (void)show;
- (void)close;
- (BOOL)isVisible;
@end
@interface WKPreferences (Omapp)
- (void)_setDeveloperExtrasEnabled:(BOOL)enabled;
@end
@interface WKWebView (Omapp)
- (NSUInteger)_mediaMutedState;
- (void)_setPageMuted:(NSUInteger)state;
- (BOOL)_isPlayingAudio;
- (id<OmappInspector>)_inspector;
- (void)_setIgnoresMouseMoveEvents:(BOOL)ignores;
@end

typedef void (*OmappCallback)(void *, const char *);

// Renderer popovers and scroll containers can cover parts of a native view.
@interface OmappViewport : NSView
@property(nonatomic, copy) NSArray<NSDictionary *> *exclusions;
@property(nonatomic) NSSize logicalSize;
@property(nonatomic) NSRect requested;
@property(nonatomic) NSEdgeInsets anchors;
@property(nonatomic) NSSize maximum;
@property(nonatomic, strong) NSData *widthRules;
@property(nonatomic) BOOL anchored;
@end

@implementation OmappViewport
- (BOOL)isFlipped { return YES; }
- (void)place {
    NSView *parent = self.superview;
    NSRect frame = _requested;
    if (_anchored && parent) {
        NSSize size = parent.bounds.size;
        if (isfinite(_anchors.left)) frame.origin.x = _anchors.left;
        if (isfinite(_anchors.top)) frame.origin.y = _anchors.top;
        if (isfinite(_anchors.left) && isfinite(_anchors.right)) {
            frame.size.width = MIN(_maximum.width, MAX(0, size.width - _anchors.right - frame.origin.x));
        }
        const double *rules = _widthRules.bytes;
        for (NSUInteger i = 0; i < _widthRules.length / sizeof(double); i += 5) {
            if (size.width > rules[i]) continue;
            CGFloat width = MIN(rules[i + 3], MAX(rules[i + 2], size.width * rules[i + 1]));
            frame.size.width = MAX(0, round(width + rules[i + 4]));
            break;
        }
        if (isfinite(_anchors.right)) frame.origin.x = size.width - _anchors.right - frame.size.width;
        if (isfinite(_anchors.bottom)) {
            CGFloat end = size.height - _anchors.bottom;
            if (isfinite(_anchors.top)) frame.size.height = MIN(_maximum.height, MAX(0, end - frame.origin.y));
            frame.origin.y = end - frame.size.height;
        }
    }
    if (parent && !parent.isFlipped) frame.origin.y = NSHeight(parent.bounds) - NSMaxY(frame);
    if (!NSEqualRects(self.frame, frame)) self.frame = frame;
}
- (void)resizeWithOldSuperviewSize:(NSSize)size {
    if (_anchored) [self place];
    else [super resizeWithOldSuperviewSize:size];
}
- (void)updateClip API_AVAILABLE(macos(13.0)) {
    if (!_exclusions.count || NSIsEmptyRect(self.frame)) {
        self.layer.mask = nil;
        return;
    }
    self.wantsLayer = YES;
    CGFloat sx = NSWidth(self.bounds) / NSWidth(self.frame), sy = NSHeight(self.bounds) / NSHeight(self.frame);
    CGMutablePathRef holes = CGPathCreateMutable();
    for (NSDictionary *rect in _exclusions) {
        NSRect area = NSMakeRect([rect[@"x"] doubleValue], [rect[@"y"] doubleValue], [rect[@"width"] doubleValue], [rect[@"height"] doubleValue]);
        CGFloat radius = MIN([rect[@"radius"] doubleValue], MIN(NSWidth(area), NSHeight(area)) / 2);
        area = NSRectFromCGRect(CGRectApplyAffineTransform(area, CGAffineTransformMakeScale(sx, sy)));
        CGPathAddRoundedRect(holes, NULL, [self convertRectToLayer:area], radius * sx, radius * sy);
    }
    CGPathRef bounds = CGPathCreateWithRect(self.layer.bounds, NULL);
    CGPathRef visible = CGPathCreateCopyBySubtractingPath(bounds, holes, false);
    CAShapeLayer *mask = [CAShapeLayer layer];
    mask.frame = self.layer.bounds;
    mask.path = visible;
    self.layer.mask = mask;
    CGPathRelease(bounds);
    CGPathRelease(holes);
    CGPathRelease(visible);
}
- (void)sizePage {
    // WebKit lays out in whole points. Scale the parent so the page keeps its logical size.
    if (!NSIsEmptyRect(self.frame)) {
        NSSize size = _logicalSize.width ? _logicalSize : self.frame.size;
        [self setBoundsSize:size];
        self.subviews.firstObject.frame = NSMakeRect(0, 0, size.width, size.height);
    }
    if (@available(macOS 13.0, *)) {
        if (_exclusions.count) [self updateClip];
    }
}
- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    [self sizePage];
}
- (NSView *)hitTest:(NSPoint)point {
    if (_exclusions.count) {
        CAShapeLayer *mask = (CAShapeLayer *)self.layer.mask;
        NSPoint local = [self convertPointToLayer:[self convertPoint:point fromView:self.superview]];
        if (!mask.path || !CGPathContainsPoint(mask.path, NULL, local, false)) return nil;
    }
    NSView *hit = [super hitTest:point];
    return hit == self ? nil : hit;
}
@end

// Holds the web views of page elements below the page view, which has holes where they show.
@interface OmappUnderlay : NSView
@property(nonatomic, weak) NSView *page;
@end

@implementation OmappUnderlay
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point {
    NSView *hit = [super hitTest:point];
    return hit == self ? nil : hit;
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (!self.trackingAreas.count) [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseMoved | NSTrackingActiveAlways | NSTrackingInVisibleRect owner:self userInfo:nil]];
}
// WebKit takes the moves over its view also where the page covers it.
- (void)mouseMoved:(NSEvent *)event {
    NSView *content = self.window.contentView;
    NSView *hit = [content hitTest:[content.superview convertPoint:event.locationInWindow fromView:nil]];
    for (NSView *viewport in self.subviews) {
        WKWebView *view = viewport.subviews.firstObject;
        if ([view respondsToSelector:@selector(_setIgnoresMouseMoveEvents:)]) [view _setIgnoresMouseMoveEvents:![hit isDescendantOf:view]];
    }
}
@end

@interface OmappBrowser : NSObject <WKNavigationDelegate, WKScriptMessageHandler, WKUIDelegate, NSWindowDelegate>
@property(nonatomic, strong) WKWebView *view;
@property(nonatomic, strong) OmappViewport *viewport;
@property(nonatomic, strong) WKContentWorld *preload;
@property(nonatomic, strong) OmappRecording *recording;
// A browser with `store` has no view: it reads and clears the data of its partition.
@property(nonatomic, strong) WKWebsiteDataStore *store;
@property(nonatomic, strong) NSWindow *window;
// The window whose focus this view of a page element watches.
@property(nonatomic, strong) NSWindow *host;
@property(nonatomic) BOOL focused;
@property(nonatomic) OmappCallback callback;
@property(nonatomic) void *context;
@property(nonatomic) BOOL visible;
@property(nonatomic) BOOL gated;
@property(nonatomic) BOOL programmatic;
@property(nonatomic) BOOL provisional;
// The navigation of the last loadURL and its number. The load events of that navigation carry the number, so a
// late event of an older load cannot pass for one of a newer load.
@property(nonatomic, strong) WKNavigation *load;
@property(nonatomic) NSInteger loads;
@property(nonatomic, strong) NSURL *target;
@property(nonatomic, copy) NSString *committedURL;
@property(nonatomic) NSInteger nextDecision;
@property(nonatomic, strong) NSMutableDictionary *decisions;
@end

static NSString *OmappString(const char *text) { return text ? [NSString stringWithUTF8String:text] : @""; }
static id OmappValue(const char *text) {
    NSData *data = [OmappString(text) dataUsingEncoding:NSUTF8StringEncoding];
    return [NSJSONSerialization JSONObjectWithData:data options:NSJSONReadingFragmentsAllowed error:nil];
}
// The number of the loadURL that a navigation belongs to, or nil for other navigations.
static NSNumber *OmappLoad(OmappBrowser *owner, WKNavigation *navigation) {
    return navigation && navigation == owner.load ? @(owner.loads) : nil;
}
static void OmappEmit(OmappBrowser *owner, NSDictionary *event) {
    if (!owner.callback) return;
    NSData *data = [NSJSONSerialization isValidJSONObject:event] ? [NSJSONSerialization dataWithJSONObject:event options:0 error:nil] : nil;
    // A snapshot has the size of the view, so only its encoding can fail.
    BOOL capture = [event[@"value"] isKindOfClass:[NSDictionary class]] && event[@"value"][@"png"];
    if (!data || (data.length > 4 * 1024 * 1024 && !capture)) {
        if ([event[@"type"] isEqual:@"message"] || [event[@"type"] isEqual:@"guest-ipc"]) event = @{ @"type": @"message", @"data": @{ @"kind": @"error", @"message": data ? @"A message of the page exceeds 4 MiB and was dropped" : @"A message of the page cannot be serialized and was dropped" }, @"url": event[@"url"] ?: @"", @"mainFrame": event[@"mainFrame"] ?: @YES };
        else if ([event[@"type"] isEqual:@"evaluation"]) event = @{ @"type": @"evaluation", @"id": event[@"id"], @"error": data ? @"Browser result exceeds 4 MiB" : @"Browser result cannot be serialized" };
        else return;
        data = [NSJSONSerialization dataWithJSONObject:event options:0 error:nil];
    }
    owner.callback(owner.context, [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding].UTF8String);
}

void omapp_browser_layout(void *handle, double x, double y, double width, double height, const double *edges, size_t count);

static NSMutableDictionary<NSString *, WKWebsiteDataStore *> *stores;

// WebKit writes cookies to disk some seconds after a change, and not when the app ends. The call is private API,
// and without it a change waits for WebKit.
static void OmappFlushCookies(WKWebsiteDataStore *store, void (^done)(void)) {
    SEL flush = NSSelectorFromString(@"_flushCookiesToDiskWithCompletionHandler:");
    WKHTTPCookieStore *cookies = store.httpCookieStore;
    if (store.persistent && [cookies respondsToSelector:flush]) ((void (*)(id, SEL, void (^)(void)))objc_msgSend)(cookies, flush, done);
    else done();
}

// Main thread. Writes the cookies of all stores before the app ends, and waits for it for a second at most.
void omapp_browser_flush(void) {
    __block NSUInteger pending = stores.count;
    for (WKWebsiteDataStore *store in stores.allValues) OmappFlushCookies(store, ^{ pending--; });
    NSDate *limit = [NSDate dateWithTimeIntervalSinceNow:1];
    while (pending && limit.timeIntervalSinceNow > 0) [NSRunLoop.currentRunLoop runMode:NSDefaultRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
}

// Before macOS 26, a store without a network process gives no cookies to a read. A fetch of its records starts
// the process.
static void OmappStartStore(WKWebsiteDataStore *store, void (^then)(void)) {
    static NSHashTable<WKWebsiteDataStore *> *started;
    if (!started) started = [NSHashTable weakObjectsHashTable];
    if ([started containsObject:store]) { then(); return; }
    [started addObject:store];
    [store fetchDataRecordsOfTypes:[NSSet setWithObject:WKWebsiteDataTypeCookies] completionHandler:^(__unused NSArray<WKWebsiteDataRecord *> *records) { then(); }];
}

static WKWebsiteDataStore *OmappDataStore(NSString *partition) {
    if (!partition.length) return [WKWebsiteDataStore nonPersistentDataStore];
    static dispatch_once_t once;
    dispatch_once(&once, ^{ stores = [NSMutableDictionary new]; });
    WKWebsiteDataStore *store = stores[partition];
    if (store) return store;
    if ([partition isEqual:@"persist:default"]) store = [WKWebsiteDataStore defaultDataStore];
    else if ([partition hasPrefix:@"persist:"]) {
        if (@available(macOS 14.0, *)) {
            NSData *name = [partition dataUsingEncoding:NSUTF8StringEncoding];
            unsigned char digest[CC_SHA256_DIGEST_LENGTH];
            CCHmac(kCCHmacAlgSHA256, "omapp-webkit-partition", sizeof("omapp-webkit-partition"), name.bytes, name.length, digest);
            store = [WKWebsiteDataStore dataStoreForIdentifier:[[NSUUID alloc] initWithUUIDBytes:digest]];
        } else return nil;
    } else store = [WKWebsiteDataStore nonPersistentDataStore];
    stores[partition] = store;
    return store;
}

@implementation OmappBrowser
- (void)windowWillClose:(NSNotification *)notification { OmappEmit(self, @{ @"type": @"closed" }); }
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    if (![message.body isKindOfClass:[NSDictionary class]]) return;
    if ([message.name isEqual:@"omappGuest"]) {
        if (message.frameInfo.mainFrame && message.world == self.preload && [message.body[@"channel"] isKindOfClass:NSString.class] && [message.body[@"args"] isKindOfClass:NSArray.class])
            OmappEmit(self, @{ @"type": @"guest-ipc", @"data": message.body });
        return;
    }
    if ([message.body[@"kind"] isEqual:@"dom-ready"]) { if (message.frameInfo.mainFrame) OmappEmit(self, @{ @"type": @"dom-ready" }); return; }
    OmappEmit(self, @{ @"type": @"message", @"data": message.body, @"url": message.frameInfo.request.URL.absoluteString ?: @"", @"mainFrame": @(message.frameInfo.mainFrame) });
}
- (void)webView:(WKWebView *)view decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))decisionHandler {
    if (!self.gated || self.programmatic || !action.targetFrame.isMainFrame || action.navigationType == WKNavigationTypeBackForward || action.navigationType == WKNavigationTypeReload || !self.callback) { decisionHandler(WKNavigationActionPolicyAllow); return; }
    NSNumber *decision = @(++self.nextDecision);
    self.decisions[decision] = [decisionHandler copy];
    OmappEmit(self, @{ @"type": @"will-navigate", @"id": decision, @"url": action.request.URL.absoluteString ?: @"" });
}
- (void)webView:(WKWebView *)view requestMediaCapturePermissionForOrigin:(WKSecurityOrigin *)origin initiatedByFrame:(WKFrameInfo *)frame type:(WKMediaCaptureType)type decisionHandler:(void (^)(WKPermissionDecision))decisionHandler {
    if (!self.callback) { decisionHandler(WKPermissionDecisionPrompt); return; }
    NSNumber *decision = @(++self.nextDecision);
    void (^decide)(WKNavigationActionPolicy) = ^(WKNavigationActionPolicy policy) { decisionHandler(policy == WKNavigationActionPolicyAllow ? WKPermissionDecisionGrant : policy == WKNavigationActionPolicyCancel ? WKPermissionDecisionDeny : WKPermissionDecisionPrompt); };
    self.decisions[decision] = [decide copy];
    NSString *port = origin.port ? [NSString stringWithFormat:@":%ld", (long)origin.port] : @"";
    OmappEmit(self, @{ @"type": @"permission", @"id": decision, @"url": frame.request.URL.absoluteString ?: @"", @"mainFrame": @(frame.mainFrame),
        @"origin": [NSString stringWithFormat:@"%@://%@%@/", origin.protocol, origin.host, port],
        @"media": type == WKMediaCaptureTypeCamera ? @[@"video"] : type == WKMediaCaptureTypeMicrophone ? @[@"audio"] : @[@"audio", @"video"] });
}
- (void)webView:(WKWebView *)view didStartProvisionalNavigation:(WKNavigation *)navigation {
    self.provisional = YES;
    NSMutableDictionary *event = [@{ @"type": @"did-start-loading", @"url": view.URL.absoluteString ?: @"" } mutableCopy];
    event[@"load"] = OmappLoad(self, navigation);
    OmappEmit(self, event);
}
- (void)webView:(WKWebView *)view didReceiveServerRedirectForProvisionalNavigation:(WKNavigation *)navigation {
    OmappEmit(self, @{ @"type": @"did-redirect-navigation", @"url": view.URL.absoluteString ?: @"" });
}
- (void)webView:(WKWebView *)view didCommitNavigation:(WKNavigation *)navigation {
    self.programmatic = NO;
    self.provisional = NO;
    self.committedURL = view.URL.absoluteString;
    OmappEmit(self, @{ @"type": @"did-navigate", @"url": view.URL.absoluteString ?: @"", @"canGoBack": @(view.canGoBack), @"canGoForward": @(view.canGoForward) });
}
- (void)observeValueForKeyPath:(NSString *)path ofObject:(WKWebView *)view change:(NSDictionary *)change context:(void *)context {
    if ([path isEqual:@"firstResponder"]) {
        NSResponder *responder = self.host.firstResponder;
        BOOL focused = [responder isKindOfClass:NSView.class] && [(NSView *)responder isDescendantOf:self.view];
        if (focused != self.focused) OmappEmit(self, @{ @"type": focused ? @"focus" : @"blur" });
        self.focused = focused;
    }
    else if ([path isEqual:@"_isPlayingAudio"]) OmappEmit(self, @{ @"type": @"audio-state-changed", @"audible": @([view _isPlayingAudio]) });
    else if ([path isEqual:@"title"]) { if (view.title.length) OmappEmit(self, @{ @"type": @"page-title-updated", @"title": view.title }); }
    else if ([path hasPrefix:@"can"]) OmappEmit(self, @{ @"type": @"history", @"canGoBack": @(view.canGoBack), @"canGoForward": @(view.canGoForward) });
    // Defer the check until URL and history updates settle. A load that the app started sets the URL before
    // the navigation begins, and that is no navigation inside a page.
    else dispatch_async(dispatch_get_main_queue(), ^{
        NSString *url = view.URL.absoluteString;
        if (self.provisional || self.programmatic || !url || [url isEqual:self.committedURL]) return;
        self.committedURL = url;
        OmappEmit(self, @{ @"type": @"did-navigate-in-page", @"url": url, @"canGoBack": @(view.canGoBack), @"canGoForward": @(view.canGoForward) });
    });
}
- (void)webView:(WKWebView *)view didFinishNavigation:(WKNavigation *)navigation {
    // WebKit updates `title` just after this call, and code reads the title when the load ends.
    NSNumber *load = OmappLoad(self, navigation);
    // For a blocked port, macOS 15 loads about:blank. Newer versions give this error.
    if (load && [view.URL.scheme isEqual:@"about"] && ![self.target.scheme.lowercaseString isEqual:@"about"]) {
        [self webView:view didFailNavigation:navigation withError:[NSError errorWithDomain:@"WebKitErrorDomain" code:103 userInfo:@{ NSLocalizedDescriptionKey: @"Not allowed to use restricted network port" }]];
        return;
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        NSMutableDictionary *event = [@{ @"type": @"did-finish-load", @"url": view.URL.absoluteString ?: @"", @"title": view.title ?: @"", @"canGoBack": @(view.canGoBack), @"canGoForward": @(view.canGoForward) } mutableCopy];
        event[@"load"] = load;
        OmappEmit(self, event);
    });
}
- (void)webView:(WKWebView *)view didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    NSMutableDictionary *event = [@{ @"type": @"did-fail-load", @"error": error.localizedDescription, @"code": @(error.code) } mutableCopy];
    event[@"load"] = OmappLoad(self, navigation);
    OmappEmit(self, event);
}
- (void)webView:(WKWebView *)view didFailProvisionalNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    self.programmatic = NO;
    self.provisional = NO;
    [self webView:view didFailNavigation:navigation withError:error];
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)view {
    OmappEmit(self, @{ @"type": @"render-process-gone" });
}
- (WKWebView *)webView:(WKWebView *)view createWebViewWithConfiguration:(WKWebViewConfiguration *)configuration forNavigationAction:(WKNavigationAction *)action windowFeatures:(WKWindowFeatures *)features {
    OmappEmit(self, @{ @"type": @"window-open", @"url": action.request.URL.absoluteString ?: @"", @"frameName": action.targetFrame ? @"" : @"_blank" });
    return nil;
}
@end

static void OmappWatchFocus(OmappBrowser *owner, NSWindow *window) {
    if (owner.host == window) return;
    [owner.host removeObserver:owner forKeyPath:@"firstResponder"];
    owner.host = window;
    [window addObserver:owner forKeyPath:@"firstResponder" options:0 context:NULL];
}

// Puts the view below the page view `parent`.
void omapp_browser_attach_below(void *handle, void *parent) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    NSView *page = (__bridge NSView *)parent, *root = page.superview;
    if (!owner.view || !root) return;
    OmappUnderlay *underlay = nil;
    for (NSView *view in root.subviews) if ([view isKindOfClass:OmappUnderlay.class]) underlay = (OmappUnderlay *)view;
    if (!underlay) {
        underlay = [[OmappUnderlay alloc] initWithFrame:page.frame];
        underlay.page = page;
        underlay.wantsLayer = YES;
        underlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        [root addSubview:underlay positioned:NSWindowBelow relativeTo:page];
    }
    owner.viewport.wantsLayer = YES;
    [underlay addSubview:owner.viewport];
    OmappWatchFocus(owner, underlay.window);
    owner.window.delegate = nil;
    [owner.window close];
    owner.window = nil;
}

// `clip` is the part of the page that shows the view: x, y, width, height and the radius of its corners.
void omapp_browser_place(void *handle, const double *bounds, const double *clip) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    if (!owner.view) return;
    omapp_browser_layout(handle, bounds[0], bounds[1], bounds[2], bounds[3], NULL, 0);
    NSRect frame = owner.viewport.frame, shown = NSMakeRect(clip[0], clip[1], clip[2], clip[3]);
    CALayer *layer = owner.viewport.layer, *mask = nil;
    [CATransaction begin];
    CATransaction.disableActions = YES;
    if (clip[4] > 0 || !NSContainsRect(NSInsetRect(shown, -1, -1), frame)) {
        mask = layer.mask ?: [CALayer layer];
        mask.backgroundColor = CGColorGetConstantColor(kCGColorBlack);
        mask.cornerRadius = clip[4];
        mask.frame = [owner.viewport convertRectToLayer:[owner.viewport convertRect:shown fromView:owner.viewport.superview]];
    }
    layer.mask = mask;
    [CATransaction commit];
}

// 0 hides the view, 1 shows it, and 2 keeps it painting without a hole of the page.
void omapp_browser_show(void *handle, int state) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    owner.visible = state != 0;
    owner.viewport.alphaValue = state == 2 ? 0 : 1;
    owner.viewport.hidden = !owner.visible || NSIsEmptyRect(owner.viewport.frame);
}

void omapp_browser_raise(void *handle) {
    OmappViewport *viewport = ((__bridge OmappBrowser *)handle).viewport;
    NSView *parent = viewport.superview;
    if ([parent isKindOfClass:OmappUnderlay.class] && parent.subviews.lastObject != viewport)
        [parent addSubview:viewport positioned:NSWindowAbove relativeTo:nil];
}

void *omapp_browser_create(void *parent, const char *optionsJSON, const char *script, OmappCallback callback, void *context) {
    if (!NSApp || ![NSThread isMainThread]) return NULL;
    NSDictionary *options = OmappValue(optionsJSON) ?: @{};
    OmappBrowser *owner = [OmappBrowser new];
    owner.visible = YES;
    owner.gated = [options[@"navigation"] boolValue];
    owner.decisions = [NSMutableDictionary new];
    owner.callback = callback;
    owner.context = context;
    WKWebViewConfiguration *configuration = [WKWebViewConfiguration new];
    WKWebsiteDataStore *store = OmappDataStore(options[@"partition"] ?: @"");
    if (!store) return NULL;
    owner.store = store;
    if ([options[@"store"] boolValue]) return (__bridge_retained void *)owner;
    configuration.websiteDataStore = store;
    WKWebpagePreferences *preferences = [WKWebpagePreferences new];
    preferences.allowsContentJavaScript = options[@"javascript"] ? [options[@"javascript"] boolValue] : YES;
    configuration.defaultWebpagePreferences = preferences;
    [configuration.userContentController addScriptMessageHandler:owner name:@"omapp"];
    if (options[@"pageScript"]) {
        [configuration.userContentController addUserScript:[[WKUserScript alloc] initWithSource:options[@"pageScript"] injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES]];
    }
    if (options[@"preload"]) {
        owner.preload = [WKContentWorld worldWithName:@"omapp.preload"];
        [configuration.userContentController addScriptMessageHandler:owner contentWorld:owner.preload name:@"omappGuest"];
        [configuration.userContentController addUserScript:[[WKUserScript alloc] initWithSource:options[@"bridge"] injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES]];
        [configuration.userContentController addUserScript:[[WKUserScript alloc] initWithSource:options[@"preload"] injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES inContentWorld:owner.preload]];
    }
    if (script) [configuration.userContentController addUserScript:[[WKUserScript alloc] initWithSource:@(script) injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:NO]];
    owner.viewport = [[OmappViewport alloc] initWithFrame:NSMakeRect(0, 0, 800, 600)];
    owner.view = [[WKWebView alloc] initWithFrame:owner.viewport.bounds configuration:configuration];
    [owner.viewport addSubview:owner.view];
    owner.view.navigationDelegate = owner;
    if ([owner.view respondsToSelector:@selector(_isPlayingAudio)]) [owner.view addObserver:owner forKeyPath:@"_isPlayingAudio" options:0 context:NULL];
    for (NSString *path in @[ @"title", @"URL", @"canGoBack", @"canGoForward" ]) [owner.view addObserver:owner forKeyPath:path options:0 context:NULL];
    owner.view.UIDelegate = owner;
    if ([options[@"userAgent"] isKindOfClass:[NSString class]]) owner.view.customUserAgent = options[@"userAgent"];
    if (parent) {
        omapp_browser_attach_below((__bridge void *)owner, parent);
    } else {
        owner.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 900, 650) styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable backing:NSBackingStoreBuffered defer:NO];
        owner.window.releasedWhenClosed = NO;
        owner.window.delegate = owner;
        owner.window.title = options[@"title"] ?: @"Browser";
        owner.window.contentView = owner.viewport;
        [owner.window center];
        if (!options[@"show"] || [options[@"show"] boolValue]) [owner.window makeKeyAndOrderFront:nil];
    }
    return (__bridge_retained void *)owner;
}

void omapp_browser_destroy(void *handle) {
    if (!handle) return;
    OmappBrowser *owner = (__bridge_transfer OmappBrowser *)handle;
    owner.callback = NULL;
    owner.context = NULL;
    for (void (^decide)(WKNavigationActionPolicy) in owner.decisions.allValues) decide(WKNavigationActionPolicyCancel);
    [owner.decisions removeAllObjects];
    [owner.view stopLoading];
    [owner.recording invalidate];
    if ([owner.view respondsToSelector:@selector(_isPlayingAudio)]) [owner.view removeObserver:owner forKeyPath:@"_isPlayingAudio"];
    for (NSString *path in @[ @"title", @"URL", @"canGoBack", @"canGoForward" ]) [owner.view removeObserver:owner forKeyPath:path];
    OmappWatchFocus(owner, nil);
    owner.view.navigationDelegate = nil;
    owner.view.UIDelegate = nil;
    [owner.view.configuration.userContentController removeScriptMessageHandlerForName:@"omapp"];
    if (owner.preload) [owner.view.configuration.userContentController removeScriptMessageHandlerForName:@"omappGuest" contentWorld:owner.preload];
    [owner.viewport removeFromSuperview];
    [owner.window close];
}

void omapp_browser_attach(void *handle, void *parent) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    if (!owner.view) return;
    NSView *previous = owner.viewport.superview, *next = (__bridge NSView *)parent;
    NSRect frame = owner.viewport.frame;
    double top = previous && !previous.isFlipped ? previous.bounds.size.height - NSMaxY(frame) : frame.origin.y;
    [owner.viewport removeFromSuperview];
    [next addSubview:owner.viewport];
    frame.origin.y = !next || next.isFlipped ? top : next.bounds.size.height - top - frame.size.height;
    if (owner.viewport.anchored) [owner.viewport place];
    else owner.viewport.frame = frame;
    owner.window.delegate = nil;
    [owner.window close];
    owner.window = nil;
}

void omapp_browser_layout(void *handle, double x, double y, double width, double height, const double *edges, size_t count) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    if (!owner.view) return;
    OmappViewport *viewport = owner.viewport;
    viewport.requested = NSMakeRect(x, y, width, height);
    viewport.anchored = edges != NULL;
    viewport.widthRules = count > 6 ? [NSData dataWithBytes:edges + 6 length:(count - 6) * sizeof(double)] : nil;
    if (edges) {
        viewport.anchors = NSEdgeInsetsMake(edges[1], edges[0], edges[3], edges[2]);
        viewport.maximum = NSMakeSize(isfinite(edges[4]) ? edges[4] : CGFLOAT_MAX, isfinite(edges[5]) ? edges[5] : CGFLOAT_MAX);
    }
    [viewport place];
    viewport.hidden = !owner.visible || (!edges && NSIsEmptyRect(viewport.frame));
}

void omapp_browser_bounds(void *handle, double x, double y, double width, double height) {
    omapp_browser_layout(handle, x, y, width, height, NULL, 0);
}

void omapp_browser_read_bounds(void *handle, double *bounds) {
    OmappViewport *viewport = ((__bridge OmappBrowser *)handle).viewport;
    NSView *parent = viewport.superview;
    NSRect frame = viewport.frame;
    bounds[0] = NSMinX(frame);
    bounds[1] = parent && !parent.isFlipped ? NSHeight(parent.bounds) - NSMaxY(frame) : NSMinY(frame);
    bounds[2] = NSWidth(frame);
    bounds[3] = NSHeight(frame);
}

bool omapp_browser_state(void *handle, const char *key) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    WKWebView *view = owner.view;
    if (!strcmp(key, "focused")) {
        NSResponder *responder = view.window.firstResponder;
        return view.window.isKeyWindow && [responder isKindOfClass:NSView.class] && [(NSView *)responder isDescendantOf:view];
    }
    if (!strcmp(key, "inspector") && [view respondsToSelector:@selector(_inspector)]) {
        id<OmappInspector> inspector = [view _inspector];
        return [(id)inspector respondsToSelector:@selector(isVisible)] && inspector.isVisible;
    }
    if (!strcmp(key, "recording")) return owner.recording.timer && !owner.recording.started;
    if (!strcmp(key, "muted")) return [view respondsToSelector:@selector(_mediaMutedState)] && ([view _mediaMutedState] & 1);
    if (!strcmp(key, "audible")) return [view respondsToSelector:@selector(_isPlayingAudio)] && [view _isPlayingAudio];
    return false;
}

// Returns NULL, or an error message for omapp_browser_free.
char *omapp_browser_command(void *handle, const char *operation, const char *argumentsJSON) {
    // Do not retain the owner: WebKit can keep pending callbacks and leak the view and web process.
    __weak OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    NSString *op = OmappString(operation);
    id args = OmappValue(argumentsJSON);
    WKWebView *view = owner.view;
    if (!view && ![op hasPrefix:@"cookies."] && ![op isEqualToString:@"clearStorage"]) return strdup("This browser has no view");
    if ([op isEqualToString:@"loadURL"]) {
        NSURL *url = [NSURL URLWithString:args];
        if (!url || ![@[@"https", @"http", @"file", @"about", @"data"] containsObject:url.scheme.lowercaseString]) return strdup("Unsupported browser URL scheme");
        owner.programmatic = YES;
        owner.load = url.isFileURL ? [view loadFileURL:url allowingReadAccessToURL:[url URLByDeletingLastPathComponent]] : [view loadRequest:[NSURLRequest requestWithURL:url]];
        owner.loads++;
        owner.target = url;
    } else if ([op isEqualToString:@"loadHTML"]) {
        owner.programmatic = YES;
        [view loadHTMLString:args[@"html"] baseURL:[NSURL URLWithString:args[@"baseURL"] ?: @"about:blank"]];
    } else if ([op isEqualToString:@"decide"]) {
        void (^decide)(WKNavigationActionPolicy) = owner.decisions[args[@"id"]];
        [owner.decisions removeObjectForKey:args[@"id"]];
        // With no answer, WebKit asks the user itself.
        if (decide) decide(args[@"allow"] == NSNull.null ? WKNavigationActionPolicyDownload : [args[@"allow"] boolValue] ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
    } else if ([op isEqualToString:@"back"]) [view goBack];
    else if ([op isEqualToString:@"forward"]) [view goForward];
    else if ([op isEqualToString:@"reload"]) [view reload];
    else if ([op isEqualToString:@"reloadOrigin"]) [view reloadFromOrigin];
    else if ([op isEqualToString:@"mute"]) {
        if (![view respondsToSelector:@selector(_setPageMuted:)] || ![view respondsToSelector:@selector(_mediaMutedState)]) return strdup("This WebKit cannot mute a tab");
        NSUInteger state = [view _mediaMutedState];
        [view _setPageMuted:[args boolValue] ? state | 1 : state & ~(NSUInteger)1];
    }
    else if ([op isEqualToString:@"inspector"]) {
        if (![view respondsToSelector:@selector(_inspector)]) return strdup("Web Inspector unavailable");
        WKPreferences *preferences = view.configuration.preferences;
        if ([args boolValue]) {
            if (![preferences respondsToSelector:@selector(_setDeveloperExtrasEnabled:)]) return strdup("Web Inspector unavailable");
            [preferences _setDeveloperExtrasEnabled:YES];
        }
        id<OmappInspector> inspector = [view _inspector];
        if (![(id)inspector respondsToSelector:[args boolValue] ? @selector(show) : @selector(close)]) return strdup("Web Inspector unavailable");
        if ([args boolValue]) [inspector show]; else [inspector close];
    }
    else if ([op isEqualToString:@"record"]) {
        if (owner.recording) return strdup("This view is already recording");
        NSNumber *request = args[@"id"];
        OmappRecording *capture = [OmappRecording new];
        owner.recording = capture;
        __weak OmappRecording *weak = capture;
        capture.started = ^(NSString *error) {
            weak.started = nil;
            if (error) {
                [weak invalidate];
                owner.recording = nil;
                OmappEmit(owner, @{ @"type": @"evaluation", @"id": request, @"error": error });
            } else OmappEmit(owner, @{ @"type": @"evaluation", @"id": request });
        };
        NSString *error = [capture begin:view path:args[@"path"] rate:[args[@"frameRate"] integerValue]];
        if (error) capture.started(error);
        else dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            OmappRecording *pending = weak;
            if (pending.started) pending.started(@"Recording timed out waiting for the first frame");
        });
    }
    else if ([op isEqualToString:@"recordingOverlay"]) {
        if (!owner.recording) return strdup("No active web view recording");
        if (args == NSNull.null) owner.recording.overlay = nil;
        else {
            NSData *data = [[NSData alloc] initWithBase64EncodedString:args options:0];
            NSBitmapImageRep *image = data ? [[NSBitmapImageRep alloc] initWithData:data] : nil;
            if (!image.CGImage) return strdup("Invalid recording overlay");
            owner.recording.overlay = image;
        }
    }
    else if ([op isEqualToString:@"finishRecording"]) {
        OmappRecording *capture = owner.recording;
        if (!capture || capture.started) return strdup("No active web view recording");
        owner.recording = nil;
        [capture.timer invalidate];
        capture.timer = nil;
        AVAssetWriter *writer = capture.writer;
        if (writer.status != AVAssetWriterStatusWriting) return strdup(writer.error.localizedDescription.UTF8String ?: "Recording failed");
        [writer endSessionAtSourceTime:CMTimeMakeWithSeconds(NSProcessInfo.processInfo.systemUptime - capture.start, 60000)];
        [capture.pixels.assetWriterInput markAsFinished];
        NSNumber *request = args[@"id"];
        [writer finishWritingWithCompletionHandler:^{
            dispatch_async(dispatch_get_main_queue(), ^{
                if (writer.status == AVAssetWriterStatusCompleted)
                    OmappEmit(owner, @{ @"type": @"evaluation", @"id": request });
                else OmappEmit(owner, @{ @"type": @"evaluation", @"id": request, @"error": writer.error.localizedDescription ?: @"Cannot finish video file" });
            });
        }];
    }
    else if ([op isEqualToString:@"stop"]) [view stopLoading];
    else if ([op isEqualToString:@"focus"]) [view.window makeFirstResponder:view];
    else if ([op isEqualToString:@"blur"]) {
        NSResponder *responder = view.window.firstResponder;
        if ([responder isKindOfClass:NSView.class] && [(NSView *)responder isDescendantOf:view])
        {
            NSView *parent = owner.viewport.superview;
            [view.window makeFirstResponder:[parent isKindOfClass:OmappUnderlay.class] ? ((OmappUnderlay *)parent).page : parent];
        }
    }
    else if ([op isEqualToString:@"userAgent"]) view.customUserAgent = [args length] ? args : nil;
    // The clipboard commands of the Edit menu act on the selection of the page.
    else if ([op isEqualToString:@"edit"]) [view tryToPerform:NSSelectorFromString(args) with:nil];
    else if ([op isEqualToString:@"visible"]) {
        owner.visible = [args boolValue];
        owner.viewport.hidden = !owner.visible || (!owner.viewport.anchored && NSIsEmptyRect(owner.viewport.frame));
    }
    else if ([op isEqualToString:@"viewport"]) {
        owner.viewport.logicalSize = args == NSNull.null ? NSZeroSize : NSMakeSize([args[@"width"] doubleValue], [args[@"height"] doubleValue]);
        [owner.viewport sizePage];
    }
    else if ([op isEqualToString:@"exclude"]) {
        if (@available(macOS 13.0, *)) {
            owner.viewport.exclusions = args;
            [owner.viewport updateClip];
        } else return strdup("View exclusions require macOS 13");
    }
    else if ([op isEqualToString:@"appearance"]) {
        view.appearance = [args isEqual:@"dark"] ? [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua] : [args isEqual:@"light"] ? [NSAppearance appearanceNamed:NSAppearanceNameAqua] : nil;
    }
    else if ([op isEqualToString:@"zoom"]) view.pageZoom = [args doubleValue];
    else if ([op isEqualToString:@"send"]) {
        if (!owner.preload) return strdup("Missing web view preload");
        [view callAsyncJavaScript:@"__omappDeliver(channel,args)" arguments:args inFrame:nil inContentWorld:owner.preload completionHandler:^(__unused id result, NSError *error) {
            if (error) OmappEmit(owner, @{ @"type": @"preload-error", @"error": error.userInfo[@"WKJavaScriptExceptionMessage"] ?: error.localizedDescription });
        }];
    }
    else if ([op isEqualToString:@"run"]) [view evaluateJavaScript:args inFrame:nil inContentWorld:WKContentWorld.pageWorld completionHandler:nil];
    else if ([op isEqualToString:@"evaluate"]) {
        NSNumber *request = args[@"id"];
        NSDictionary *arguments = @{ @"source": args[@"script"] };
        void (^done)(id, NSError *) = ^(id value, NSError *error) {
            if (!owner.callback) return;
            NSMutableDictionary *event = [@{ @"type": @"evaluation", @"id": request } mutableCopy];
            if (error) event[@"error"] = error.userInfo[@"WKJavaScriptExceptionMessage"] ?: error.localizedDescription;
            else if (value) event[@"value"] = value;
            OmappEmit(owner, event);
        };
        // CSP can block page-world eval. The isolated world works but has separate globals.
        [view callAsyncJavaScript:@"return await (0,eval)(source)" arguments:arguments inFrame:nil inContentWorld:WKContentWorld.pageWorld completionHandler:^(id value, NSError *error) {
            if ([error.userInfo[@"WKJavaScriptExceptionMessage"] hasPrefix:@"EvalError: Refused to evaluate"]) [owner.view callAsyncJavaScript:@"return await (0,eval)(source)" arguments:arguments inFrame:nil inContentWorld:[WKContentWorld worldWithName:@"omapp"] completionHandler:done];
            else done(value, error);
        }];
    } else if ([op hasPrefix:@"cookies."]) {
        NSNumber *request = args[@"id"];
        WKHTTPCookieStore *store = owner.store.httpCookieStore;
        if ([op isEqualToString:@"cookies.flush"]) {
            OmappFlushCookies(owner.store, ^{ OmappEmit(owner, @{ @"type": @"evaluation", @"id": request, @"value": [NSNull null] }); });
        } else if ([op isEqualToString:@"cookies.set"]) {
            NSDictionary *details = args[@"details"];
            NSURL *url = [NSURL URLWithString:details[@"url"]];
            NSMutableDictionary *properties = [@{ NSHTTPCookieName: details[@"name"], NSHTTPCookieValue: details[@"value"], NSHTTPCookieDomain: details[@"domain"] ?: url.host ?: @"", NSHTTPCookiePath: details[@"path"] ?: @"/", NSHTTPCookieOriginURL: url ?: [NSURL URLWithString:@"about:blank"] } mutableCopy];
            if ([details[@"secure"] boolValue]) properties[NSHTTPCookieSecure] = @"TRUE";
            if ([details[@"httpOnly"] boolValue]) properties[@"HttpOnly"] = @"TRUE";
            if (details[@"expirationDate"]) properties[NSHTTPCookieExpires] = [NSDate dateWithTimeIntervalSince1970:[details[@"expirationDate"] doubleValue]];
            NSHTTPCookie *cookie = [NSHTTPCookie cookieWithProperties:properties];
            if (!cookie) return strdup("Invalid cookie properties");
            [store setCookie:cookie completionHandler:^{ OmappEmit(owner, @{ @"type": @"evaluation", @"id": request, @"value": [NSNull null] }); }];
        } else OmappStartStore(owner.store, ^{
            [store getAllCookies:^(NSArray<NSHTTPCookie *> *cookies) {
                NSMutableArray *matches = [NSMutableArray new];
                NSDictionary *filter = args[@"filter"] ?: @{};
                NSURL *url = filter[@"url"] ? [NSURL URLWithString:filter[@"url"]] : nil;
                dispatch_group_t group = dispatch_group_create();
                for (NSHTTPCookie *cookie in cookies) {
                    NSString *domain = [cookie.domain hasPrefix:@"."] ? [cookie.domain substringFromIndex:1] : cookie.domain;
                    if (filter[@"name"] && ![cookie.name isEqual:filter[@"name"]]) continue;
                    NSString *wanted = filter[@"domain"];
                    if (wanted && ![domain isEqual:[wanted hasPrefix:@"."] ? [wanted substringFromIndex:1] : wanted]) continue;
                    if (filter[@"path"] && ![cookie.path isEqual:filter[@"path"]]) continue;
                    if (url && ![url.host isEqual:domain] && !([cookie.domain hasPrefix:@"."] && [url.host hasSuffix:[@"." stringByAppendingString:domain]])) continue;
                    NSString *requestPath = url.path.length ? url.path : @"/";
                    if (url && (![requestPath hasPrefix:cookie.path] || (requestPath.length > cookie.path.length && ![cookie.path hasSuffix:@"/"] && [requestPath characterAtIndex:cookie.path.length] != '/') || (cookie.secure && ![url.scheme isEqual:@"https"]))) continue;
                    if ([op isEqualToString:@"cookies.remove"]) {
                        dispatch_group_enter(group);
                        [store deleteCookie:cookie completionHandler:^{ dispatch_group_leave(group); }];
                    } else [matches addObject:@{ @"name": cookie.name, @"value": cookie.value, @"domain": cookie.domain, @"path": cookie.path, @"secure": @(cookie.secure), @"httpOnly": @(cookie.HTTPOnly), @"session": @(!cookie.expiresDate), @"expirationDate": cookie.expiresDate ? @(cookie.expiresDate.timeIntervalSince1970) : [NSNull null] }];
                }
                dispatch_group_notify(group, dispatch_get_main_queue(), ^{ OmappEmit(owner, @{ @"type": @"evaluation", @"id": request, @"value": [op isEqualToString:@"cookies.remove"] ? [NSNull null] : matches }); });
            }];
        });
    } else if ([op isEqualToString:@"clearStorage"]) {
        NSNumber *request = args[@"id"];
        NSSet *types = WKWebsiteDataStore.allWebsiteDataTypes;
        if ([args[@"cache"] boolValue]) {
            types = [NSSet setWithObjects:WKWebsiteDataTypeDiskCache, WKWebsiteDataTypeMemoryCache, nil];
        } else if (args[@"storages"]) {
            NSDictionary *names = @{
                @"cookies": WKWebsiteDataTypeCookies,
                @"localstorage": WKWebsiteDataTypeLocalStorage,
                @"indexdb": WKWebsiteDataTypeIndexedDBDatabases,
                @"websql": WKWebsiteDataTypeWebSQLDatabases,
                @"cachestorage": WKWebsiteDataTypeFetchCache,
                @"serviceworkers": WKWebsiteDataTypeServiceWorkerRegistrations,
            };
            NSMutableSet *selected = [NSMutableSet set];
            for (NSString *name in args[@"storages"]) {
                NSString *type = names[name.lowercaseString];
                if (type) [selected addObject:type];
            }
            types = selected;
        }
        [owner.store removeDataOfTypes:types modifiedSince:NSDate.distantPast completionHandler:^{ OmappEmit(owner, @{ @"type": @"evaluation", @"id": request, @"value": [NSNull null] }); }];
    } else if ([op isEqualToString:@"capture"]) {
        NSNumber *request = args[@"id"];
        WKSnapshotConfiguration *configuration = [WKSnapshotConfiguration new];
        if (args[@"rect"]) {
            NSDictionary *rect = args[@"rect"];
            configuration.rect = NSMakeRect([rect[@"x"] doubleValue], [rect[@"y"] doubleValue], [rect[@"width"] doubleValue], [rect[@"height"] doubleValue]);
        }
        [view takeSnapshotWithConfiguration:configuration completionHandler:^(NSImage *image, NSError *error) {
            if (!owner.callback) return;
            if (error) { OmappEmit(owner, @{ @"type": @"evaluation", @"id": request, @"error": error.localizedDescription }); return; }
            NSBitmapImageRep *bitmap = [NSBitmapImageRep imageRepWithData:image.TIFFRepresentation];
            NSData *data = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
            OmappEmit(owner, data ? @{ @"type": @"evaluation", @"id": request, @"value": @{ @"png": [data base64EncodedStringWithOptions:0], @"width": @(bitmap.pixelsWide), @"height": @(bitmap.pixelsHigh) } } : @{ @"type": @"evaluation", @"id": request, @"error": @"Could not encode browser snapshot" });
        }];
    } else return strdup("Unknown browser operation");
    return NULL;
}

// Gives `done` the pixels of the shown view as premultiplied RGBA at the scale of its window, or NULL.
void omapp_browser_snapshot(void *handle, void (*done)(void *, const uint8_t *, size_t, size_t), void *context) {
    __weak OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    WKWebView *view = owner.view;
    if (!view || owner.viewport.hidden || !view.window) { done(context, NULL, 0, 0); return; }
    CGFloat scale = view.window.backingScaleFactor;
    [view takeSnapshotWithConfiguration:[WKSnapshotConfiguration new] completionHandler:^(NSImage *image, NSError *error) {
        size_t width = (size_t)round(image.size.width * scale), height = (size_t)round(image.size.height * scale);
        if (error || !width || !height) { done(context, NULL, 0, 0); return; }
        uint8_t *pixels = calloc(width * height, 4);
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef bitmap = CGBitmapContextCreate(pixels, width, height, 8, width * 4, space, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(space);
        CGImageRef cg = [image CGImageForProposedRect:NULL context:nil hints:nil];
        if (bitmap && cg) CGContextDrawImage(bitmap, CGRectMake(0, 0, width, height), cg);
        done(context, bitmap && cg ? pixels : NULL, width, height);
        if (bitmap) CGContextRelease(bitmap);
        free(pixels);
    }];
}

void omapp_browser_free(char *text) { free(text); }
