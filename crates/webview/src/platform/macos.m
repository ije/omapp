#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <CommonCrypto/CommonCrypto.h>
#import <objc/message.h>
#include <stdlib.h>
#include <string.h>

typedef void (*OmappCallback)(void *, const char *);

@interface OmappBrowser : NSObject <WKNavigationDelegate, WKScriptMessageHandler, WKUIDelegate, NSWindowDelegate>
@property(nonatomic, strong) WKWebView *view;
// A browser with `store` has no view: it reads and clears the data of its partition.
@property(nonatomic, strong) WKWebsiteDataStore *store;
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic) OmappCallback callback;
@property(nonatomic) void *context;
@property(nonatomic) BOOL visible;
@property(nonatomic) BOOL gated;
@property(nonatomic) BOOL programmatic;
@property(nonatomic) BOOL provisional;
@property(nonatomic, copy) NSString *committedURL;
@property(nonatomic) NSInteger nextDecision;
@property(nonatomic, strong) NSMutableDictionary *decisions;
@property(nonatomic, weak) NSView *page;
@end

static NSString *OmappString(const char *text) { return text ? [NSString stringWithUTF8String:text] : @""; }
static id OmappValue(const char *text) {
    NSData *data = [OmappString(text) dataUsingEncoding:NSUTF8StringEncoding];
    return [NSJSONSerialization JSONObjectWithData:data options:NSJSONReadingFragmentsAllowed error:nil];
}
static void OmappEmit(OmappBrowser *owner, NSDictionary *event) {
    if (!owner.callback) return;
    NSData *data = [NSJSONSerialization isValidJSONObject:event] ? [NSJSONSerialization dataWithJSONObject:event options:0 error:nil] : nil;
    // A snapshot has the size of the view, so only its encoding can fail.
    BOOL capture = [event[@"value"] isKindOfClass:[NSDictionary class]] && event[@"value"][@"png"];
    if (!data || (data.length > 4 * 1024 * 1024 && !capture)) {
        if ([event[@"type"] isEqual:@"message"]) event = @{ @"type": @"message", @"data": @{ @"kind": @"error", @"message": data ? @"A message of the page exceeds 4 MiB and was dropped" : @"A message of the page cannot be serialized and was dropped" }, @"url": event[@"url"], @"mainFrame": event[@"mainFrame"] };
        else if ([event[@"type"] isEqual:@"evaluation"]) event = @{ @"type": @"evaluation", @"id": event[@"id"], @"error": data ? @"Browser result exceeds 4 MiB" : @"Browser result cannot be serialized" };
        else return;
        data = [NSJSONSerialization dataWithJSONObject:event options:0 error:nil];
    }
    owner.callback(owner.context, [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding].UTF8String);
}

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
    if ([message.body[@"kind"] isEqual:@"dom-ready"]) { if (message.frameInfo.mainFrame) OmappEmit(self, @{ @"type": @"dom-ready" }); return; }
    OmappEmit(self, @{ @"type": @"message", @"data": message.body, @"url": message.frameInfo.request.URL.absoluteString ?: @"", @"mainFrame": @(message.frameInfo.mainFrame) });
}
- (void)webView:(WKWebView *)view decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))decisionHandler {
    if (!self.gated || self.programmatic || !action.targetFrame.isMainFrame || action.navigationType == WKNavigationTypeBackForward || action.navigationType == WKNavigationTypeReload || !self.callback) { decisionHandler(WKNavigationActionPolicyAllow); return; }
    NSNumber *decision = @(++self.nextDecision);
    self.decisions[decision] = [decisionHandler copy];
    OmappEmit(self, @{ @"type": @"will-navigate", @"id": decision, @"url": action.request.URL.absoluteString ?: @"" });
}
- (void)webView:(WKWebView *)view didStartProvisionalNavigation:(WKNavigation *)navigation {
    self.provisional = YES;
    OmappEmit(self, @{ @"type": @"did-start-loading", @"url": view.URL.absoluteString ?: @"" });
}
- (void)webView:(WKWebView *)view didCommitNavigation:(WKNavigation *)navigation {
    self.programmatic = NO;
    self.provisional = NO;
    self.committedURL = view.URL.absoluteString;
    OmappEmit(self, @{ @"type": @"did-navigate", @"url": view.URL.absoluteString ?: @"", @"canGoBack": @(view.canGoBack), @"canGoForward": @(view.canGoForward) });
}
- (void)observeValueForKeyPath:(NSString *)path ofObject:(WKWebView *)view change:(NSDictionary *)change context:(void *)context {
    if ([path isEqual:@"title"]) { if (view.title.length) OmappEmit(self, @{ @"type": @"page-title-updated", @"title": view.title }); }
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
    dispatch_async(dispatch_get_main_queue(), ^{
        OmappEmit(self, @{ @"type": @"did-finish-load", @"url": view.URL.absoluteString ?: @"", @"title": view.title ?: @"", @"canGoBack": @(view.canGoBack), @"canGoForward": @(view.canGoForward) });
    });
}
- (void)webView:(WKWebView *)view didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    OmappEmit(self, @{ @"type": @"did-fail-load", @"error": error.localizedDescription, @"code": @(error.code) });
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
    if (script) [configuration.userContentController addUserScript:[[WKUserScript alloc] initWithSource:@(script) injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:NO]];
    owner.view = [[WKWebView alloc] initWithFrame:NSMakeRect(0, 0, 800, 600) configuration:configuration];
    owner.view.navigationDelegate = owner;
    for (NSString *path in @[ @"title", @"URL", @"canGoBack", @"canGoForward" ]) [owner.view addObserver:owner forKeyPath:path options:0 context:NULL];
    owner.view.UIDelegate = owner;
    if (@available(macOS 13.3, *)) owner.view.inspectable = [options[@"inspectable"] boolValue];
    if ([options[@"userAgent"] isKindOfClass:[NSString class]]) owner.view.customUserAgent = options[@"userAgent"];
    if (parent) {
        [(__bridge NSView *)parent addSubview:owner.view];
    } else {
        owner.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 900, 650) styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable backing:NSBackingStoreBuffered defer:NO];
        owner.window.releasedWhenClosed = NO;
        owner.window.delegate = owner;
        owner.window.title = options[@"title"] ?: @"Browser";
        owner.window.contentView = owner.view;
        [owner.window center];
        if (!options[@"show"] || [options[@"show"] boolValue]) [owner.window makeKeyAndOrderFront:nil];
    }
    return (__bridge_retained void *)owner;
}

// Puts the view at the left side of the window and the page view in the space that is left. No width takes
// it out.
double omapp_browser_dock(void *handle, double width) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    NSView *view = owner.view;
    if (!view) return 0;
    if (!owner.page) owner.page = view.superview;
    NSView *page = owner.page, *content = page.superview;
    if (!content) return 0;
    NSSize size = content.bounds.size;
    // The page keeps 240 points, or half of a small window.
    if (width > 0) width = MIN(width, MAX(size.width / 2, size.width - 240));
    if (width > 0) {
        if (view.superview != content) [content addSubview:view];
        view.autoresizingMask = NSViewHeightSizable | NSViewMaxXMargin;
        view.frame = NSMakeRect(0, 0, width, size.height);
    } else [view removeFromSuperview];
    page.frame = NSMakeRect(width, 0, MAX(1, size.width - width), size.height);
    return content.window ? size.height - content.window.contentLayoutRect.size.height : 0;
}

void omapp_browser_destroy(void *handle) {
    if (!handle) return;
    if (((__bridge OmappBrowser *)handle).page) omapp_browser_dock(handle, 0);
    OmappBrowser *owner = (__bridge_transfer OmappBrowser *)handle;
    owner.callback = NULL;
    owner.context = NULL;
    for (void (^decide)(WKNavigationActionPolicy) in owner.decisions.allValues) decide(WKNavigationActionPolicyCancel);
    [owner.decisions removeAllObjects];
    [owner.view stopLoading];
    for (NSString *path in @[ @"title", @"URL", @"canGoBack", @"canGoForward" ]) [owner.view removeObserver:owner forKeyPath:path];
    owner.view.navigationDelegate = nil;
    owner.view.UIDelegate = nil;
    [owner.view.configuration.userContentController removeScriptMessageHandlerForName:@"omapp"];
    [owner.view removeFromSuperview];
    [owner.window close];
}

void omapp_browser_attach(void *handle, void *parent) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    if (!owner.view) return;
    NSView *previous = owner.view.superview, *next = (__bridge NSView *)parent;
    NSRect frame = owner.view.frame;
    double top = previous && !previous.isFlipped ? previous.bounds.size.height - NSMaxY(frame) : frame.origin.y;
    [owner.view removeFromSuperview];
    [next addSubview:owner.view];
    frame.origin.y = !next || next.isFlipped ? top : next.bounds.size.height - top - frame.size.height;
    owner.view.frame = frame;
    owner.window.delegate = nil;
    [owner.window close];
    owner.window = nil;
}

void omapp_browser_bounds(void *handle, double x, double y, double width, double height) {
    OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    if (!owner.view) return;
    NSView *parent = owner.view.superview;
    owner.view.hidden = !owner.visible || width <= 0 || height <= 0;
    owner.view.frame = NSMakeRect(x, parent && !parent.isFlipped ? parent.bounds.size.height - y - height : y, MAX(0, width), MAX(0, height));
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
        if (url.isFileURL) [view loadFileURL:url allowingReadAccessToURL:[url URLByDeletingLastPathComponent]];
        else [view loadRequest:[NSURLRequest requestWithURL:url]];
    } else if ([op isEqualToString:@"loadHTML"]) {
        owner.programmatic = YES;
        [view loadHTMLString:args[@"html"] baseURL:[NSURL URLWithString:args[@"baseURL"] ?: @"about:blank"]];
    } else if ([op isEqualToString:@"decide"]) {
        void (^decide)(WKNavigationActionPolicy) = owner.decisions[args[@"id"]];
        [owner.decisions removeObjectForKey:args[@"id"]];
        if (decide) decide([args[@"allow"] boolValue] ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
    } else if ([op isEqualToString:@"back"]) [view goBack];
    else if ([op isEqualToString:@"forward"]) [view goForward];
    else if ([op isEqualToString:@"reload"]) [view reload];
    else if ([op isEqualToString:@"stop"]) [view stopLoading];
    else if ([op isEqualToString:@"focus"]) [view.window makeFirstResponder:view];
    else if ([op isEqualToString:@"visible"]) {
        owner.visible = [args boolValue];
        view.hidden = !owner.visible || view.frame.size.width <= 0 || view.frame.size.height <= 0;
    }
    else if ([op isEqualToString:@"appearance"]) {
        view.appearance = [args isEqual:@"dark"] ? [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua] : [args isEqual:@"light"] ? [NSAppearance appearanceNamed:NSAppearanceNameAqua] : nil;
    }
    else if ([op isEqualToString:@"zoom"]) view.pageZoom = [args doubleValue];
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
        [owner.store removeDataOfTypes:WKWebsiteDataStore.allWebsiteDataTypes modifiedSince:NSDate.distantPast completionHandler:^{ OmappEmit(owner, @{ @"type": @"evaluation", @"id": request, @"value": [NSNull null] }); }];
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
    } else if ([op isEqualToString:@"inspect"]) {
        if (@available(macOS 13.3, *)) view.inspectable = YES;
        // WebKit has no public API for opening its inspector window.
        SEL inspectorSelector = NSSelectorFromString(@"_inspector");
        if (![view respondsToSelector:inspectorSelector]) return strdup("Use Safari Develop to inspect this view");
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Warc-performSelector-leaks"
        id inspector = [view performSelector:inspectorSelector];
        SEL show = NSSelectorFromString(@"show");
        if (![inspector respondsToSelector:show]) return strdup("Use Safari Develop to inspect this view");
        [inspector performSelector:show];
#pragma clang diagnostic pop
    } else return strdup("Unknown browser operation");
    return NULL;
}

// Gives `done` the pixels of the shown view as premultiplied RGBA at the scale of its window, or NULL.
void omapp_browser_snapshot(void *handle, void (*done)(void *, const uint8_t *, size_t, size_t), void *context) {
    __weak OmappBrowser *owner = (__bridge OmappBrowser *)handle;
    WKWebView *view = owner.view;
    if (!view || view.hidden || !view.window) { done(context, NULL, 0, 0); return; }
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
