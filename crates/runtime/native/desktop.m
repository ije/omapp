#import <AppKit/AppKit.h>
#import <Security/Security.h>
#import <CommonCrypto/CommonCrypto.h>
#import <UserNotifications/UserNotifications.h>
#import <Carbon/Carbon.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <IOKit/ps/IOPowerSources.h>
#import <IOKit/ps/IOPSKeys.h>
#import <IOKit/pwr_mgt/IOPMLib.h>
#import <AVFoundation/AVCaptureDevice.h>
#import <LocalAuthentication/LocalAuthentication.h>
#import <ServiceManagement/ServiceManagement.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <SystemConfiguration/SystemConfiguration.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <stdint.h>
#include <stdatomic.h>
#include <os/lock.h>
#include <stdlib.h>
#include <string.h>
#include <fcntl.h>
#include <sys/file.h>
#include <unistd.h>
#include <errno.h>
#include <dlfcn.h>
#include <pwd.h>
#include <sys/sysctl.h>

static NSString *OmappThemeSource = @"system";
static NSDictionary *OmappAboutOptions;
static void (*OmappWake)(void);
static void (*OmappVoiceOver)(bool);
static _Atomic(uint32_t) OmappThemeCache = UINT32_MAX;

static uint32_t OmappReadTheme(void) {
    NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
    NSAppearance *appearance = NSApp.effectiveAppearance ?: NSAppearance.currentDrawingAppearance;
    BOOL dark = [OmappThemeSource isEqual:@"dark"] || ([OmappThemeSource isEqual:@"system"] && [[appearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]] isEqual:NSAppearanceNameDarkAqua]);
    return dark | (workspace.accessibilityDisplayShouldIncreaseContrast << 1)
        | (workspace.accessibilityDisplayShouldInvertColors << 2)
        | (workspace.accessibilityDisplayShouldReduceTransparency << 3)
        | (workspace.accessibilityDisplayShouldDifferentiateWithoutColor << 4)
        | (workspace.accessibilityDisplayShouldReduceMotion << 5);
}

// Pages read this on their thread, and only the main thread can ask NSScreen.
static _Atomic(int) OmappDisplayP3 = -1;

bool omapp_display_p3(void) {
    int p3 = atomic_load_explicit(&OmappDisplayP3, memory_order_relaxed);
    return p3 < 0 ? [NSScreen.mainScreen canRepresentDisplayGamut:NSDisplayGamutP3] : p3;
}

// Draws `image` into premultiplied BGRA pixels from `allocate`, in sRGB or Display P3, and releases it.
static bool OmappImageDraw(CGImageRef image, uint8_t *(*allocate)(void *, size_t, size_t), void *context, bool p3) {
    if (!image) return false;
    size_t width = CGImageGetWidth(image), height = CGImageGetHeight(image);
    uint8_t *pixels = allocate(context, width, height);
    CGColorSpaceRef space = CGColorSpaceCreateWithName(p3 ? kCGColorSpaceDisplayP3 : kCGColorSpaceSRGB);
    CGContextRef bitmap = pixels ? CGBitmapContextCreate(pixels, width, height, 8, width * 4, space, kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little) : NULL;
    CGColorSpaceRelease(space);
    if (bitmap) CGContextDrawImage(bitmap, CGRectMake(0, 0, width, height), image);
    CGContextRelease(bitmap);
    CGImageRelease(image);
    return bitmap;
}

bool omapp_image_decode(const uint8_t *bytes, size_t length, uint8_t *(*allocate)(void *, size_t, size_t), void *context) {
    @autoreleasepool {
        CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, length, kCFAllocatorNull);
        CGImageSourceRef source = CGImageSourceCreateWithData(data, NULL);
        CFRelease(data);
        if (!source) return false;
        // Only these web formats decode, so a file that works on macOS also works with the other platforms' decoders.
        NSString *type = (__bridge NSString *)CGImageSourceGetType(source);
        CGImageRef image = NULL;
        if ([type isEqual:@"public.avif"]) {
            // As in Chrome, the irot and imir properties of AVIF apply, and EXIF orientation of WebP doesn't.
            NSDictionary *properties = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
            NSNumber *side = @(MAX([properties[(id)kCGImagePropertyPixelWidth] intValue], [properties[(id)kCGImagePropertyPixelHeight] intValue]));
            NSDictionary *options = @{(id)kCGImageSourceCreateThumbnailFromImageAlways: @YES, (id)kCGImageSourceCreateThumbnailWithTransform: @YES, (id)kCGImageSourceThumbnailMaxPixelSize: side};
            image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
        } else if (type && [@[@"org.webmproject.webp", @"com.microsoft.bmp", @"com.microsoft.ico"] containsObject:type]) {
            image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
        }
        CFRelease(source);
        return OmappImageDraw(image, allocate, context, false);
    }
}

// A JPEG at most `side` pixels on its longest side. ImageIO scales in the DCT, so the whole image is never in memory.
bool omapp_image_thumbnail(const uint8_t *bytes, size_t length, size_t side, bool turn, uint8_t *(*allocate)(void *, size_t, size_t), void *context, bool *p3) {
    @autoreleasepool {
        CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, length, kCFAllocatorNull);
        CGImageSourceRef source = CGImageSourceCreateWithData(data, NULL);
        CFRelease(data);
        if (!source) return false;
        NSDictionary *options = @{(id)kCGImageSourceCreateThumbnailFromImageAlways: @YES, (id)kCGImageSourceCreateThumbnailWithTransform: @(turn), (id)kCGImageSourceThumbnailMaxPixelSize: @(side)};
        CGImageRef image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
        CFRelease(source);
        if (!image) return false;
        *p3 = CGColorSpaceIsWideGamutRGB(CGImageGetColorSpace(image));
        return OmappImageDraw(image, allocate, context, *p3);
    }
}

static int OmappTagOrder(const void *a, const void *b) {
    CTFontTableTag x = *(const CTFontTableTag *)a, y = *(const CTFontTableTag *)b;
    return (x > y) - (x < y);
}

#define OmappPut16(at, value) (at)[0] = (uint8_t)((value) >> 8), (at)[1] = (uint8_t)(value)
#define OmappPut32(at, value) OmappPut16(at, (value) >> 16), OmappPut16((at) + 2, value)

bool omapp_font_sfnt(const uint8_t *bytes, size_t length, uint8_t *(*allocate)(void *, size_t), void *context) {
    CFDataRef data = CFDataCreate(NULL, bytes, (CFIndex)length);
    CFArrayRef descriptors = data ? CTFontManagerCreateFontDescriptorsFromData(data) : NULL;
    if (data) CFRelease(data);
    CTFontRef font = descriptors && CFArrayGetCount(descriptors) ? CTFontCreateWithFontDescriptor(CFArrayGetValueAtIndex(descriptors, 0), 0, NULL) : NULL;
    if (descriptors) CFRelease(descriptors);
    if (!font) return false;
    // The array holds the tags themselves, not CFNumbers.
    CFArrayRef list = CTFontCopyAvailableTables(font, kCTFontTableOptionNoOptions);
    CFIndex count = list ? CFArrayGetCount(list) : 0;
    CTFontTableTag *tags = malloc(count * sizeof *tags);
    CFDataRef *tables = malloc(count * sizeof *tables);
    for (CFIndex i = 0; i < count; i++) tags[i] = (CTFontTableTag)(uintptr_t)CFArrayGetValueAtIndex(list, i);
    if (list) CFRelease(list);
    qsort(tags, count, sizeof *tags, OmappTagOrder);
    uint32_t version = 0x00010000, kept = 0;
    size_t size = 0;
    for (CFIndex i = 0; i < count; i++) {
        CFDataRef table = CTFontCopyTable(font, tags[i], kCTFontTableOptionNoOptions);
        if (!table) continue;
        if (tags[i] == 'CFF ' || tags[i] == 'CFF2') version = 'OTTO';
        tags[kept] = tags[i];
        tables[kept++] = table;
        size += ((size_t)CFDataGetLength(table) + 3) & ~(size_t)3;
    }
    CFRelease(font);
    uint32_t offset = 12 + 16 * kept;
    uint8_t *out = kept ? allocate(context, offset + size) : NULL;
    if (out) {
        uint32_t power = 1, shift = 0;
        while (power * 2 <= kept) power *= 2, shift++;
        OmappPut32(out, version);
        OmappPut16(out + 4, kept);
        OmappPut16(out + 6, power * 16);
        OmappPut16(out + 8, shift);
        OmappPut16(out + 10, kept * 16 - power * 16);
        for (uint32_t i = 0; i < kept; i++) {
            uint32_t length = (uint32_t)CFDataGetLength(tables[i]), sum = 0;
            uint8_t *record = out + 12 + 16 * i, *table = out + offset;
            memcpy(table, CFDataGetBytePtr(tables[i]), length);
            for (uint32_t at = 0; at < length; at += 4) sum += (uint32_t)table[at] << 24 | (uint32_t)table[at + 1] << 16 | (uint32_t)table[at + 2] << 8 | table[at + 3];
            OmappPut32(record, tags[i]);
            OmappPut32(record + 4, sum);
            OmappPut32(record + 8, offset);
            OmappPut32(record + 12, length);
            offset += (length + 3) & ~3u;
        }
    }
    for (uint32_t i = 0; i < kept; i++) CFRelease(tables[i]);
    free(tags);
    free(tables);
    return out;
}

uint32_t omapp_theme_state(void) {
    uint32_t state = atomic_load_explicit(&OmappThemeCache, memory_order_relaxed);
    return state == UINT32_MAX ? OmappReadTheme() : state;
}

static NSString *OmappString(const char *text) { return text ? [NSString stringWithUTF8String:text] : @""; }
static NSString *OmappJSON(id value) {
    if (!value) value = [NSNull null];
    NSData *data = [NSJSONSerialization dataWithJSONObject:value options:NSJSONWritingFragmentsAllowed error:nil];
    return data ? [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] : @"null";
}
static id OmappValue(const char *text) {
    NSData *data = [OmappString(text) dataUsingEncoding:NSUTF8StringEncoding];
    return [NSJSONSerialization JSONObjectWithData:data options:NSJSONReadingFragmentsAllowed error:nil];
}

static NSData *OmappSecretLookup(OSStatus *status);
// Disable secret storage if no keychain exists, or macOS prompts for a reset. Cache the result.
static NSData *OmappSecret(OSStatus *status) {
    static NSData *secret;
    static OSStatus result;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        const char *home = getenv("HOME");
        struct passwd *user = getpwuid(getuid());
        // Like Chromium, tests can run without the keychain. The key is fixed, so it protects nothing.
        if ([NSProcessInfo.processInfo.arguments containsObject:@"--use-mock-keychain"]) secret = [NSMutableData dataWithLength:64];
        else if (home && user && strcmp(home, user->pw_dir) != 0) result = errSecNoDefaultKeychain;
        else secret = OmappSecretLookup(&result);
    });
    *status = result;
    return secret;
}

static NSData *OmappSecretLookup(OSStatus *status) {
    NSString *service = [NSBundle.mainBundle.bundleIdentifier ?: @"org.omapp.runtime" stringByAppendingString:@".safe-storage"];
    NSDictionary *query = @{ (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword, (__bridge id)kSecAttrService: service, (__bridge id)kSecAttrAccount: @"encryption-key", (__bridge id)kSecReturnData: @YES };
    CFTypeRef existing = NULL;
    *status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &existing);
    if (*status == errSecSuccess) return CFBridgingRelease(existing);
    if (*status != errSecItemNotFound) return nil;
    NSMutableData *secret = [NSMutableData dataWithLength:64];
    *status = SecRandomCopyBytes(kSecRandomDefault, secret.length, secret.mutableBytes);
    if (*status != errSecSuccess) return nil;
    NSMutableDictionary *item = [query mutableCopy];
    [item removeObjectForKey:(__bridge id)kSecReturnData];
    item[(__bridge id)kSecValueData] = secret;
    item[(__bridge id)kSecAttrAccessible] = (__bridge id)kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
    *status = SecItemAdd((__bridge CFDictionaryRef)item, NULL);
    if (*status == errSecDuplicateItem) {
        *status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &existing);
        return *status == errSecSuccess ? CFBridgingRelease(existing) : nil;
    }
    return *status == errSecSuccess ? secret : nil;
}

static NSDictionary *OmappSecureStorage(NSString *op, NSString *args) {
    id result;
    OSStatus status;
    NSData *secret = OmappSecret(&status);
    if ([op isEqualToString:@"safeStorage.available"]) result = @(secret.length == 64);
    else {
        if (secret.length != 64) return @{ @"error": [NSString stringWithFormat:@"Keychain access failed (%d)", (int)status] };
        const unsigned char *key = secret.bytes;
        if ([op isEqualToString:@"safeStorage.encrypt"]) {
            NSData *plain = [args dataUsingEncoding:NSUTF8StringEncoding];
            NSMutableData *encrypted = [NSMutableData dataWithLength:21 + plain.length + kCCBlockSizeAES128];
            unsigned char *bytes = encrypted.mutableBytes;
            memcpy(bytes, "OMAPP", 5);
            if (SecRandomCopyBytes(kSecRandomDefault, 16, bytes + 5) != errSecSuccess) return @{ @"error": @"Secure randomness failed" };
            size_t written = 0;
            CCCryptorStatus cryptStatus = CCCrypt(kCCEncrypt, kCCAlgorithmAES, kCCOptionPKCS7Padding, key, 32, bytes + 5, plain.bytes, plain.length, bytes + 21, encrypted.length - 21, &written);
            if (cryptStatus != kCCSuccess) return @{ @"error": @"Encryption failed" };
            encrypted.length = 21 + written;
            unsigned char mac[CC_SHA256_DIGEST_LENGTH];
            CCHmac(kCCHmacAlgSHA256, key + 32, 32, encrypted.bytes, encrypted.length, mac);
            [encrypted appendBytes:mac length:sizeof(mac)];
            result = [encrypted base64EncodedStringWithOptions:0];
        } else if ([op isEqualToString:@"safeStorage.decrypt"]) {
            NSData *encrypted = [[NSData alloc] initWithBase64EncodedString:args options:0];
            const unsigned char *bytes = encrypted.bytes;
            if (encrypted.length < 69 || memcmp(bytes, "OMAPP", 5)) return @{ @"error": @"Invalid encrypted data" };
            unsigned char mac[CC_SHA256_DIGEST_LENGTH];
            CCHmac(kCCHmacAlgSHA256, key + 32, 32, bytes, encrypted.length - sizeof(mac), mac);
            unsigned char difference = 0;
            for (size_t i = 0; i < sizeof(mac); i++) difference |= mac[i] ^ bytes[encrypted.length - sizeof(mac) + i];
            if (difference) return @{ @"error": @"Encrypted data authentication failed" };
            NSMutableData *plain = [NSMutableData dataWithLength:encrypted.length];
            size_t written = 0;
            CCCryptorStatus cryptStatus = CCCrypt(kCCDecrypt, kCCAlgorithmAES, kCCOptionPKCS7Padding, key, 32, bytes + 5, bytes + 21, encrypted.length - 53, plain.mutableBytes, plain.length, &written);
            if (cryptStatus != kCCSuccess) return @{ @"error": @"Decryption failed" };
            plain.length = written;
            result = [[NSString alloc] initWithData:plain encoding:NSUTF8StringEncoding];
            if (!result) return @{ @"error": @"Decrypted data is not UTF-8" };
        } else return @{ @"error": @"Unknown secure storage operation" };
    }
    return @{ @"value": result };
}

// Queue events under a lock: AppKit does not serve main dispatch blocks inside nested menus or modal panels.
static os_unfair_lock OmappEventsLock = OS_UNFAIR_LOCK_INIT;
static BOOL OmappPowerObserved;
static NSMutableArray *OmappEvents;
static void OmappNativeEmit(NSDictionary *event) {
    os_unfair_lock_lock(&OmappEventsLock);
    if (!OmappEvents) OmappEvents = [NSMutableArray new];
    if (OmappEvents.count >= 4096) [OmappEvents removeObjectAtIndex:0];
    // A move replaces the move before it that main did not read yet. That one woke main already.
    NSDictionary *last = OmappEvents.lastObject;
    BOOL moved = [event[@"event"] isEqual:@"mouse-move"] && [last[@"event"] isEqual:@"mouse-move"] && [last[@"id"] isEqual:event[@"id"]];
    if (moved) OmappEvents[OmappEvents.count - 1] = event;
    else [OmappEvents addObject:event];
    os_unfair_lock_unlock(&OmappEventsLock);
    if (!moved && OmappWake) OmappWake();
}
static void OmappSources(NSDictionary *args) API_AVAILABLE(macos(14.0)) {
    void (^reply)(id) = ^(id value) {
        OmappNativeEmit(@{ @"type": @"reply", @"id": args[@"async"], @"value": value });
    };
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dlopen("/System/Library/Frameworks/ScreenCaptureKit.framework/ScreenCaptureKit", RTLD_LAZY);
    });
    Class content = NSClassFromString(@"SCShareableContent");
    if (!content) return reply(@{ @"error": @"ScreenCaptureKit is unavailable" });
    [content getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES completionHandler:^(SCShareableContent *list, NSError *error) {
        if (!list) return reply(@{ @"error": error.localizedDescription ?: @"Cannot read screen sources" });
        NSMutableArray *sources = [NSMutableArray new];
        dispatch_group_t group = dispatch_group_create();
        void (^add)(NSMutableDictionary *, SCContentFilter *, CGSize) = ^(NSMutableDictionary *source, SCContentFilter *filter, CGSize size) {
            [sources addObject:source];
            if (size.width <= 0 || size.height <= 0) return;
            CGFloat scale = MIN([args[@"width"] doubleValue] / size.width, [args[@"height"] doubleValue] / size.height);
            if (scale <= 0) return;
            SCStreamConfiguration *config = [NSClassFromString(@"SCStreamConfiguration") new];
            config.width = MAX(1, round(size.width * scale));
            config.height = MAX(1, round(size.height * scale));
            config.showsCursor = NO;
            config.ignoreShadowsSingleWindow = YES;
            dispatch_group_enter(group);
            [NSClassFromString(@"SCScreenshotManager") captureImageWithFilter:filter configuration:config completionHandler:^(CGImageRef image, NSError *failure) {
                if (image && !failure) {
                    NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithCGImage:image];
                    NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                    source[@"png"] = [png base64EncodedStringWithOptions:0];
                }
                dispatch_group_leave(group);
            }];
        };
        if ([args[@"screen"] boolValue]) for (SCDisplay *display in list.displays) {
            NSString *name = list.displays.count == 1 ? @"Entire Screen" : [NSString stringWithFormat:@"Screen %lu", sources.count + 1];
            NSString *identifier = [NSString stringWithFormat:@"screen:%u:0", display.displayID];
            SCContentFilter *filter = [[NSClassFromString(@"SCContentFilter") alloc] initWithDisplay:display excludingWindows:@[]];
            add([@{ @"id": identifier, @"name": name, @"display_id": @(display.displayID).stringValue } mutableCopy], filter, display.frame.size);
        }
        if ([args[@"window"] boolValue]) for (SCWindow *window in list.windows) {
            if (window.windowLayer != 0 || CGRectIsEmpty(window.frame)) continue;
            NSString *name = window.title.length ? window.title : window.owningApplication.applicationName;
            NSString *identifier = [NSString stringWithFormat:@"window:%u:0", window.windowID];
            NSMutableDictionary *source = [@{ @"id": identifier, @"name": name ?: @"", @"display_id": @"" } mutableCopy];
            if ([args[@"icons"] boolValue] && window.owningApplication) {
                source[@"path"] = [NSRunningApplication runningApplicationWithProcessIdentifier:window.owningApplication.processID].bundleURL.path;
            }
            SCContentFilter *filter = [[NSClassFromString(@"SCContentFilter") alloc] initWithDesktopIndependentWindow:window];
            add(source, filter, window.frame.size);
        }
        dispatch_group_notify(group, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ reply(sources); });
    }];
}
static void OmappLater(dispatch_block_t block) {
    CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopCommonModes, block);
    CFRunLoopWakeUp(CFRunLoopGetMain());
}

@interface OmappNative : NSObject <UNUserNotificationCenterDelegate>
@property(nonatomic, strong) NSMutableDictionary *hotkeys;
@property(nonatomic) int lockFD;
@property(nonatomic, copy) NSString *instanceNotice;
@property(nonatomic) uint32_t themeState;
- (void)menuAction:(NSMenuItem *)item;
- (void)screensChanged:(NSNotification *)notification;
- (void)keyAction:(NSMenuItem *)item;
- (void)themeChanged:(NSNotification *)notification;
- (void)powerChanged:(NSNotification *)notification;
- (void)secondInstance:(NSNotification *)notification;
- (void)about:(id)sender;
@end
@implementation OmappNative
- (void)secondInstance:(NSNotification *)notification {
    if (self.lockFD < 0) return;
    NSString *message = notification.userInfo[@"message"];
    if (![message isKindOfClass:[NSString class]]) return;
    id value = OmappValue(message.UTF8String);
    if ([value isKindOfClass:[NSDictionary class]]) OmappNativeEmit(@{ @"type": @"app", @"event": @"second-instance", @"args": value[@"argv"] ?: @[], @"cwd": value[@"cwd"] ?: @"", @"data": value[@"data"] ?: [NSNull null] });
}
- (void)about:(id)sender {
    [NSApp orderFrontStandardAboutPanelWithOptions:OmappAboutOptions ?: @{}];
}
- (void)menuAction:(NSMenuItem *)item {
    if ([item.representedObject isEqual:@"checkbox"]) item.state = item.state == NSControlStateValueOn ? NSControlStateValueOff : NSControlStateValueOn;
    if ([item.representedObject isEqual:@"radio"]) {
        NSArray *items = item.menu.itemArray;
        NSInteger start = [items indexOfObject:item], end = start;
        while (start > 0 && [[items[start - 1] representedObject] isEqual:@"radio"]) start--;
        while (end + 1 < (NSInteger)items.count && [[items[end + 1] representedObject] isEqual:@"radio"]) end++;
        for (NSInteger i = start; i <= end; i++) [items[i] setState:items[i] == item ? NSControlStateValueOn : NSControlStateValueOff];
    }
    NSEventModifierFlags flags = NSEvent.modifierFlags;
    OmappNativeEmit(@{ @"type": @"menu", @"id": @(item.tag), @"checked": @(item.state == NSControlStateValueOn), @"shift": @((flags & NSEventModifierFlagShift) != 0), @"control": @((flags & NSEventModifierFlagControl) != 0), @"alt": @((flags & NSEventModifierFlagOption) != 0), @"meta": @((flags & NSEventModifierFlagCommand) != 0), @"accelerator": @(NSApp.currentEvent.type == NSEventTypeKeyDown) });
}
- (void)screensChanged:(NSNotification *)notification {
    atomic_store_explicit(&OmappDisplayP3, [NSScreen.mainScreen canRepresentDisplayGamut:NSDisplayGamutP3], memory_order_relaxed);
    OmappNativeEmit(@{ @"type": @"screen" });
}
- (void)keyAction:(NSMenuItem *)item {
    NSArray *command = item.representedObject;
    if ([NSApp sendAction:NSSelectorFromString(command[0]) to:nil from:item]) return;
    NSWindow *window = NSApp.keyWindow;
    Class page = NSClassFromString(@"OmappView");
    NSResponder *responder = window.firstResponder;
    if (![responder isKindOfClass:page]) return;
    NSArray *key = command[1];
    NSString *text = [key[2] intValue] == kVK_Delete ? @"\177" : key[0];
    NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:[key[1] unsignedIntegerValue] timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil characters:text charactersIgnoringModifiers:text isARepeat:NO keyCode:[key[2] unsignedShortValue]];
    [responder performKeyEquivalent:event];
}
- (void)themeChanged:(NSNotification *)notification {
    uint32_t state = OmappReadTheme();
    if (state == self.themeState) return;
    self.themeState = state;
    if (atomic_load_explicit(&OmappThemeCache, memory_order_relaxed) != UINT32_MAX) atomic_store_explicit(&OmappThemeCache, state, memory_order_relaxed);
    OmappNativeEmit(@{ @"type": @"theme" });
}
- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    if ([keyPath isEqual:@"voiceOverEnabled"]) {
        bool enabled = NSWorkspace.sharedWorkspace.voiceOverEnabled;
        OmappLater(^{ OmappVoiceOver(enabled); });
        return;
    }
    [self themeChanged:nil];
}
- (void)powerChanged:(NSNotification *)notification {
    NSDictionary *events = @{ NSWorkspaceWillSleepNotification: @"suspend", NSWorkspaceDidWakeNotification: @"resume", NSWorkspaceWillPowerOffNotification: @"shutdown", NSProcessInfoThermalStateDidChangeNotification: @"thermal-state-change" };
    NSString *event = events[notification.name];
    // The owner observes from the start, but an event before `power.init` would reach a later listener as an old one.
    if (event && OmappPowerObserved) OmappNativeEmit(@{ @"type": @"power", @"event": event });
}
- (void)userNotificationCenter:(UNUserNotificationCenter *)center didReceiveNotificationResponse:(UNNotificationResponse *)response withCompletionHandler:(void (^)(void))completionHandler {
    OmappNativeEmit(@{ @"type": @"notification", @"id": response.notification.request.identifier, @"event": @"click" });
    completionHandler();
}
- (void)userNotificationCenter:(UNUserNotificationCenter *)center willPresentNotification:(UNNotification *)notification withCompletionHandler:(void (^)(UNNotificationPresentationOptions))completionHandler {
    completionHandler(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionSound);
}
@end

@interface OmappDockProgress : NSView
@property double value;
@end
@implementation OmappDockProgress
- (void)drawRect:(NSRect)dirty {
    NSRect rect = NSInsetRect(self.bounds, 1, 1);
    NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:rect xRadius:rect.size.height / 2 yRadius:rect.size.height / 2];
    path.lineWidth = 2;
    [NSColor.grayColor set];
    [path stroke];
    rect = NSInsetRect(rect, 2, 2);
    [[NSBezierPath bezierPathWithRoundedRect:rect xRadius:rect.size.height / 2 yRadius:rect.size.height / 2] addClip];
    rect.size.width = floor(rect.size.width * self.value);
    [[NSColor colorWithSRGBRed:0.2 green:0.6 blue:1 alpha:1] set];
    NSRectFill(rect);
}
@end

static OSStatus OmappHotkey(EventHandlerCallRef handler, EventRef event, void *data) {
    (void)handler; (void)data;
    EventHotKeyID key;
    OSStatus status = GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID, NULL, sizeof(key), NULL, &key);
    if (status == noErr) OmappNativeEmit(@{ @"type": @"shortcut", @"id": @(key.id) });
    return status;
}

static OmappNative *OmappNativeOwner(void) {
    static OmappNative *owner;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        owner = [OmappNative new];
        owner.lockFD = -1;
        owner.hotkeys = [NSMutableDictionary new];
        owner.themeState = omapp_theme_state();
        [[NSDistributedNotificationCenter defaultCenter] addObserver:owner selector:@selector(themeChanged:) name:@"AppleInterfaceThemeChangedNotification" object:nil];
        [NSWorkspace.sharedWorkspace.notificationCenter addObserver:owner selector:@selector(themeChanged:) name:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification object:nil];
        for (NSString *name in @[NSWorkspaceWillSleepNotification, NSWorkspaceDidWakeNotification, NSWorkspaceWillPowerOffNotification]) [[NSWorkspace sharedWorkspace].notificationCenter addObserver:owner selector:@selector(powerChanged:) name:name object:nil];
        [[NSNotificationCenter defaultCenter] addObserver:owner selector:@selector(powerChanged:) name:NSProcessInfoThermalStateDidChangeNotification object:nil];
        [[NSNotificationCenter defaultCenter] addObserver:owner selector:@selector(screensChanged:) name:NSApplicationDidChangeScreenParametersNotification object:nil];
        EventTypeSpec type = { kEventClassKeyboard, kEventHotKeyPressed };
        InstallApplicationEventHandler(OmappHotkey, 1, &type, NULL, NULL);
    });
    return owner;
}

bool omapp_ax_observe(void (*changed)(bool)) {
    OmappVoiceOver = changed;
    [NSWorkspace.sharedWorkspace addObserver:OmappNativeOwner() forKeyPath:@"voiceOverEnabled" options:0 context:NULL];
    return NSWorkspace.sharedWorkspace.voiceOverEnabled;
}

void omapp_ax_title(NSView *view, const uint8_t *bytes, size_t len) {
    view.window.accessibilityTitle = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
    NSAccessibilityPostNotification(view.window, NSAccessibilityTitleChangedNotification);
}

typedef void (*OmappAXAction)(uint64_t, size_t, uint64_t, const uint8_t *, size_t);

@interface OmappAXElement : NSAccessibilityElement
@property(nonatomic) uint64_t page, revision;
@property(nonatomic) size_t node;
@property(nonatomic) OmappAXAction action;
@property(nonatomic) BOOL focused, pressable, focusable, field, writable;
@property(nonatomic) NSInteger priority;
@property(nonatomic) NSRange range;
@end
@implementation OmappAXElement
- (BOOL)sendAction:(NSArray *)command {
    if (!self.action || !self.accessibilityEnabled) return NO;
    NSData *data = [NSJSONSerialization dataWithJSONObject:command options:0 error:nil];
    if (!data) return NO;
    self.action(self.page, self.node, self.revision, data.bytes, data.length);
    return YES;
}
- (BOOL)isAccessibilityFocused { return self.focused; }
- (void)setAccessibilityFocused:(BOOL)on {
    if (on && self.focusable) [self sendAction:@[@"focus"]];
}
- (BOOL)accessibilityPerformPress {
    return self.pressable && [self sendAction:@[@"press"]];
}
- (void)updateValue:(id)value {
    [super setAccessibilityValue:value];
}
- (void)setAccessibilityValue:(id)value {
    if (self.writable && [value isKindOfClass:NSString.class]) [self sendAction:@[@"set", value]];
}
- (NSInteger)accessibilityNumberOfCharacters {
    return self.field ? [self.accessibilityValue length] : 0;
}
- (NSString *)accessibilityStringForRange:(NSRange)range {
    NSUInteger length = self.accessibilityNumberOfCharacters;
    if (!self.field || range.location > length || range.length > length - range.location) return nil;
    return [self.accessibilityValue substringWithRange:range];
}
- (NSRange)accessibilitySelectedTextRange { return self.range; }
- (NSString *)accessibilitySelectedText { return [self accessibilityStringForRange:self.range]; }
- (void)setAccessibilitySelectedTextRange:(NSRange)range {
    NSUInteger length = self.accessibilityNumberOfCharacters;
    if (self.field && range.location <= length && range.length <= length - range.location)
        [self sendAction:@[@"select", @(range.location), @(NSMaxRange(range))]];
}
- (void)setAccessibilitySelectedText:(NSString *)text {
    if (self.writable && text) [self sendAction:@[@"replace", text]];
}
- (BOOL)isAccessibilitySelectorAllowed:(SEL)selector {
    if (selector == @selector(accessibilityPerformPress)) return self.pressable && self.accessibilityEnabled;
    if (selector == @selector(setAccessibilityFocused:)) return self.focusable && self.accessibilityEnabled;
    if (selector == @selector(setAccessibilityValue:) || selector == @selector(setAccessibilitySelectedText:))
        return self.writable && self.accessibilityEnabled;
    if (selector == @selector(setAccessibilitySelectedTextRange:)) return self.field && self.accessibilityEnabled;
    if (selector == @selector(accessibilitySelectedText) || selector == @selector(accessibilitySelectedTextRange) ||
        selector == @selector(accessibilityNumberOfCharacters) || selector == @selector(accessibilityStringForRange:))
        return self.field;
    return [super isAccessibilitySelectorAllowed:selector];
}
@end

// A separate group leaves the native controls and web views in AppKit's own tree.
@interface OmappAXGroup : NSView
@property(nonatomic, weak) OmappAXElement *focus;
@property(nonatomic, copy) NSArray<OmappAXElement *> *items;
@end
@implementation OmappAXGroup
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (id)accessibilityFocusedUIElement { return self.focus ?: self; }
- (id)accessibilityHitTest:(NSPoint)point {
    for (OmappAXElement *item in self.items.reverseObjectEnumerator)
        if (NSPointInRect(point, item.accessibilityFrame)) return item;
    return self;
}
@end

void omapp_ax_update(NSView *view, uint64_t window, const uint8_t *bytes, size_t len, OmappAXAction action) {
    OmappAXGroup *group = nil;
    for (NSView *child in view.subviews) if ([child isKindOfClass:OmappAXGroup.class]) {
        group = (OmappAXGroup *)child;
        break;
    }
    if (!len) {
        for (OmappAXElement *item in group.items) item.action = NULL;
        [group removeFromSuperview];
        return;
    }
    if (!group) {
        group = [[OmappAXGroup alloc] initWithFrame:view.bounds];
        group.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        group.accessibilityElement = YES;
        group.accessibilityRole = NSAccessibilityGroupRole;
        [view addSubview:group positioned:NSWindowBelow relativeTo:nil];
    }
    NSData *data = [NSData dataWithBytesNoCopy:(void *)bytes length:len freeWhenDone:NO];
    NSArray *rows = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    NSMutableDictionary *old = [NSMutableDictionary new];
    for (OmappAXElement *item in group.items) old[@(item.node)] = item;
    NSMutableArray<OmappAXElement *> *items = [NSMutableArray arrayWithCapacity:rows.count];
    NSMutableDictionary *children = [NSMutableDictionary new];
    OmappAXElement *focus = nil;
    BOOL layout = NO;
    for (NSDictionary *row in rows) {
        NSNumber *node = row[@"id"];
        NSString *role = row[@"role"][0], *subrole = row[@"role"][1], *label = row[@"label"];
        OmappAXElement *item = old[node];
        if (![item.accessibilityRole isEqual:role]) {
            item.action = NULL;
            item = [OmappAXElement new];
            item.accessibilityRole = role;
            item.accessibilityElement = YES;
            item.page = window;
            item.node = node.unsignedLongLongValue;
            layout = YES;
        }
        [old removeObjectForKey:node];
        id parent = row[@"parent"];
        NSArray *rect = row[@"bounds"];
        CGFloat x = [rect[0] doubleValue], y = [rect[1] doubleValue], height = [rect[3] doubleValue];
        if (parent == NSNull.null) {
            item.accessibilityParent = group;
            item.priority = 0;
            y = NSHeight(group.bounds) - y - height;
        } else {
            NSUInteger index = [parent unsignedIntegerValue];
            NSArray *outer = rows[index][@"bounds"];
            item.accessibilityParent = items[index];
            item.priority = items[index].priority;
            x -= [outer[0] doubleValue];
            y = [outer[1] doubleValue] + [outer[3] doubleValue] - y - height;
        }
        if (!children[parent]) children[parent] = [NSMutableArray new];
        [children[parent] addObject:item];
        [items addObject:item];
        item.accessibilityFrameInParentSpace = NSMakeRect(x, y, [rect[2] doubleValue], height);
        item.revision = [row[@"revision"] unsignedLongLongValue];
        item.accessibilityEnabled = [row[@"enabled"] boolValue];
        item.pressable = [row[@"pressable"] boolValue];
        item.focusable = [row[@"focusable"] boolValue];
        item.focused = [row[@"focused"] boolValue];
        if (item.focused) focus = item;
        if (row[@"live"] != NSNull.null) {
            item.priority = [row[@"live"] isEqual:@"assertive"] ? NSAccessibilityPriorityHigh :
                [row[@"live"] isEqual:@"polite"] ? NSAccessibilityPriorityMedium : 0;
        }
        item.field = row[@"selection"] != NSNull.null;
        item.writable = item.field && ![row[@"read_only"] boolValue];
        id value = row[@"value"] == NSNull.null ? nil : row[@"value"];
        if (row[@"toggled"] != NSNull.null) {
            value = row[@"toggled"];
            if ([role isEqual:@"AXButton"]) subrole = @"AXToggle";
        }
        if ([role isEqual:@"AXStaticText"]) { value = label; label = nil; }
        if (row[@"level"] != NSNull.null && [role isEqual:@"AXHeading"]) value = row[@"level"];
        if ([subrole isEqual:@"AXTabButton"]) value = row[@"selected"] == NSNull.null ? @NO : row[@"selected"];
        item.accessibilitySubrole = subrole.length ? subrole : nil;
        item.accessibilityHelp = [row[@"description"] length] ? row[@"description"] : nil;
        item.accessibilityPlaceholderValue = row[@"placeholder"] == NSNull.null ? nil : row[@"placeholder"];
        item.accessibilityRoleDescription = row[@"role_description"] == NSNull.null ? nil : row[@"role_description"];
        item.accessibilityRequired = [row[@"required"] boolValue];
        item.accessibilityDisclosureLevel = row[@"level"] == NSNull.null ? 0 : [row[@"level"] integerValue];
        BOOL expanded = row[@"expanded"] != NSNull.null && [row[@"expanded"] boolValue];
        BOOL selected = row[@"selected"] != NSNull.null && [row[@"selected"] boolValue];
        if (item.accessibilityExpanded != expanded || item.accessibilitySelected != selected) layout = YES;
        item.accessibilityExpanded = expanded;
        item.accessibilitySelected = selected;
        BOOL changed = (label || item.accessibilityLabel) && ![label isEqual:item.accessibilityLabel];
        if (item.action && changed) layout = YES;
        BOOL updated = (value || item.accessibilityValue) && ![value isEqual:item.accessibilityValue];
        if (item.priority && group.items) {
            NSString *message = [role isEqual:@"AXStaticText"] ? (updated ? value : nil) : (changed ? label : nil);
            if (message.length) NSAccessibilityPostNotificationWithUserInfo(NSApp, NSAccessibilityAnnouncementRequestedNotification,
                @{NSAccessibilityAnnouncementKey: message, NSAccessibilityPriorityKey: @(item.priority)});
        }
        item.accessibilityLabel = label;
        if (updated) {
            [item updateValue:value];
            if (item.action) NSAccessibilityPostNotification(item, NSAccessibilityValueChangedNotification);
        }
        if (item.field) {
            NSUInteger a = [row[@"selection"][0] unsignedIntegerValue], b = [row[@"selection"][1] unsignedIntegerValue];
            NSRange range = NSMakeRange(MIN(a,b), MAX(a,b) - MIN(a,b));
            if (!NSEqualRanges(item.range, range)) {
                item.range = range;
                if (item.action) NSAccessibilityPostNotification(item, NSAccessibilitySelectedTextChangedNotification);
            }
        }
        item.action = action;
    }
    for (OmappAXElement *item in old.allValues) item.action = NULL;
    for (NSUInteger i = 0; i < items.count; ++i) {
        NSArray *nested = children[@(i)];
        if ((nested || items[i].accessibilityChildren.count) && ![nested isEqual:items[i].accessibilityChildren]) {
            items[i].accessibilityChildren = nested;
            layout = YES;
        }
    }
    group.items = items;
    NSArray *roots = children[NSNull.null] ?: @[];
    if (layout || ![roots isEqual:group.accessibilityChildren]) {
        group.accessibilityChildren = roots;
        NSAccessibilityPostNotification(group, NSAccessibilityLayoutChangedNotification);
    }
    if (group.focus != focus) {
        group.focus = focus;
        NSAccessibilityPostNotification(focus ?: group, NSAccessibilityFocusedUIElementChangedNotification);
    }
}

void omapp_theme_observe(void (*wake)(void)) {
    OmappWake = wake;
    atomic_store_explicit(&OmappDisplayP3, [NSScreen.mainScreen canRepresentDisplayGamut:NSDisplayGamutP3], memory_order_relaxed);
    NSApp.appearance = [OmappThemeSource isEqual:@"system"] ? nil : [NSAppearance appearanceNamed:[OmappThemeSource isEqual:@"dark"] ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    OmappNative *owner = OmappNativeOwner();
    atomic_store_explicit(&OmappThemeCache, owner.themeState, memory_order_relaxed);
    [NSApp addObserver:owner forKeyPath:@"effectiveAppearance" options:0 context:NULL];
    [owner themeChanged:nil];
}

static NSArray *OmappAccelerator(NSString *accelerator) {
    static NSDictionary *keys;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSMutableDictionary *map = [NSMutableDictionary new];
        const char *plain = "abcdefghijklmnopqrstuvwxyz0123456789-=,./[];'`\\", *shifted = ")!@#$%^&*(_+<>?{}:\"~|", *base = "0123456789-=,./[];'`\\";
        const int codes[] = { kVK_ANSI_A, kVK_ANSI_B, kVK_ANSI_C, kVK_ANSI_D, kVK_ANSI_E, kVK_ANSI_F, kVK_ANSI_G, kVK_ANSI_H, kVK_ANSI_I, kVK_ANSI_J, kVK_ANSI_K, kVK_ANSI_L, kVK_ANSI_M, kVK_ANSI_N, kVK_ANSI_O, kVK_ANSI_P, kVK_ANSI_Q, kVK_ANSI_R, kVK_ANSI_S, kVK_ANSI_T, kVK_ANSI_U, kVK_ANSI_V, kVK_ANSI_W, kVK_ANSI_X, kVK_ANSI_Y, kVK_ANSI_Z, kVK_ANSI_0, kVK_ANSI_1, kVK_ANSI_2, kVK_ANSI_3, kVK_ANSI_4, kVK_ANSI_5, kVK_ANSI_6, kVK_ANSI_7, kVK_ANSI_8, kVK_ANSI_9, kVK_ANSI_Minus, kVK_ANSI_Equal, kVK_ANSI_Comma, kVK_ANSI_Period, kVK_ANSI_Slash, kVK_ANSI_LeftBracket, kVK_ANSI_RightBracket, kVK_ANSI_Semicolon, kVK_ANSI_Quote, kVK_ANSI_Grave, kVK_ANSI_Backslash };
        const int keypad[] = { kVK_ANSI_Keypad0, kVK_ANSI_Keypad1, kVK_ANSI_Keypad2, kVK_ANSI_Keypad3, kVK_ANSI_Keypad4, kVK_ANSI_Keypad5, kVK_ANSI_Keypad6, kVK_ANSI_Keypad7, kVK_ANSI_Keypad8, kVK_ANSI_Keypad9 };
        const int functions[] = { kVK_F1, kVK_F2, kVK_F3, kVK_F4, kVK_F5, kVK_F6, kVK_F7, kVK_F8, kVK_F9, kVK_F10, kVK_F11, kVK_F12, kVK_F13, kVK_F14, kVK_F15, kVK_F16, kVK_F17, kVK_F18, kVK_F19, kVK_F20 };
        for (size_t i = 0; plain[i]; i++) map[[NSString stringWithFormat:@"%c", plain[i]]] = @[[NSString stringWithFormat:@"%c", plain[i]], @(codes[i]), @NO];
        for (size_t i = 0; shifted[i]; i++) map[[NSString stringWithFormat:@"%c", shifted[i]]] = @[[NSString stringWithFormat:@"%c", shifted[i]], map[[NSString stringWithFormat:@"%c", base[i]]][1], @YES];
        for (int i = 0; i < 10; i++) map[[NSString stringWithFormat:@"num%d", i]] = @[[NSString stringWithFormat:@"%d", i], @(keypad[i]), @NO];
        for (int i = 0; i < 24; i++) { unichar key = NSF1FunctionKey + i; map[[NSString stringWithFormat:@"f%d", i + 1]] = @[[NSString stringWithCharacters:&key length:1], @(i < 20 ? functions[i] : -1), @NO]; }
        NSString *(^function)(unichar) = ^NSString *(unichar key) { return [NSString stringWithCharacters:&key length:1]; };
        [map addEntriesFromDictionary:@{ @"plus": @[@"+", @(kVK_ANSI_Equal), @YES], @"space": @[@" ", @(kVK_Space), @NO], @"tab": @[@"\t", @(kVK_Tab), @NO], @"backspace": @[@"\b", @(kVK_Delete), @NO], @"delete": @[function(NSDeleteFunctionKey), @(kVK_ForwardDelete), @NO], @"insert": @[function(NSInsertFunctionKey), @(kVK_Help), @NO], @"return": @[@"\r", @(kVK_Return), @NO], @"enter": @[@"\r", @(kVK_Return), @NO], @"escape": @[@"\e", @(kVK_Escape), @NO], @"esc": @[@"\e", @(kVK_Escape), @NO],
            @"up": @[function(NSUpArrowFunctionKey), @(kVK_UpArrow), @NO], @"down": @[function(NSDownArrowFunctionKey), @(kVK_DownArrow), @NO], @"left": @[function(NSLeftArrowFunctionKey), @(kVK_LeftArrow), @NO], @"right": @[function(NSRightArrowFunctionKey), @(kVK_RightArrow), @NO], @"home": @[function(NSHomeFunctionKey), @(kVK_Home), @NO], @"end": @[function(NSEndFunctionKey), @(kVK_End), @NO], @"pageup": @[function(NSPageUpFunctionKey), @(kVK_PageUp), @NO], @"pagedown": @[function(NSPageDownFunctionKey), @(kVK_PageDown), @NO], @"printscreen": @[function(NSPrintScreenFunctionKey), @-1, @NO],
            @"numdec": @[@".", @(kVK_ANSI_KeypadDecimal), @NO], @"numadd": @[@"+", @(kVK_ANSI_KeypadPlus), @NO], @"numsub": @[@"-", @(kVK_ANSI_KeypadMinus), @NO], @"nummult": @[@"*", @(kVK_ANSI_KeypadMultiply), @NO], @"numdiv": @[@"/", @(kVK_ANSI_KeypadDivide), @NO],
            @"volumeup": @[@"", @(kVK_VolumeUp), @NO], @"volumedown": @[@"", @(kVK_VolumeDown), @NO], @"volumemute": @[@"", @(kVK_Mute), @NO], @"capslock": @[@"", @(kVK_CapsLock), @NO], @"numlock": @[@"", @-1, @NO], @"scrolllock": @[@"", @-1, @NO], @"mediaplaypause": @[@"", @-1, @NO], @"medianexttrack": @[@"", @-1, @NO], @"mediaprevioustrack": @[@"", @-1, @NO], @"mediastop": @[@"", @-1, @NO] }];
        keys = map;
    });
    NSArray *parts = [accelerator componentsSeparatedByString:@"+"];
    NSArray *key = keys[[parts.lastObject lowercaseString]];
    NSUInteger modifiers = 0;
    for (NSUInteger i = 0; i + 1 < parts.count; i++) {
        NSString *part = [parts[i] lowercaseString];
        if ([@[@"command", @"cmd", @"commandorcontrol", @"cmdorctrl", @"super", @"meta"] containsObject:part]) modifiers |= NSEventModifierFlagCommand;
        else if ([@[@"control", @"ctrl"] containsObject:part]) modifiers |= NSEventModifierFlagControl;
        else if ([@[@"alt", @"option", @"altgr"] containsObject:part]) modifiers |= NSEventModifierFlagOption;
        else if ([part isEqual:@"shift"]) modifiers |= NSEventModifierFlagShift;
        else return nil;
    }
    return key ? @[key[0], @(modifiers), key[1], key[2]] : nil;
}

// A path, or a data URL of a nativeImage. `;template` in the data URL marks a template image.
static NSImage *OmappIcon(NSString *path, CGFloat maxHeight) {
    if (!path.length) return nil;
    if ([path hasPrefix:@"data:"]) {
        NSRange comma = [path rangeOfString:@","];
        NSData *data = comma.location == NSNotFound ? nil : [[NSData alloc] initWithBase64EncodedString:[path substringFromIndex:NSMaxRange(comma)] options:0];
        NSImage *image = data ? [[NSImage alloc] initWithData:data] : nil;
        if (!image || !image.valid || image.size.height <= 0) return nil;
        image.template = [[path substringToIndex:comma.location] containsString:@";template"];
        if (image.size.height > maxHeight) image.size = NSMakeSize(image.size.width * maxHeight / image.size.height, maxHeight);
        return image;
    }
    NSImage *image = [[NSImage alloc] initWithContentsOfFile:path];
    if (!image || !image.valid || image.size.height <= 0) return nil;
    NSString *stem = path.stringByDeletingPathExtension;
    if (![stem hasSuffix:@"@2x"]) {
        NSString *retina = [[stem stringByAppendingString:@"@2x"] stringByAppendingPathExtension:path.pathExtension];
        NSImageRep *rep = [NSImageRep imageRepWithContentsOfFile:retina];
        if (rep) { rep.size = image.size; [image addRepresentation:rep]; }
    }
    image.template = [stem hasSuffix:@"Template"] || [stem hasSuffix:@"Template@2x"];
    if (image.size.height > maxHeight) image.size = NSMakeSize(image.size.width * maxHeight / image.size.height, maxHeight);
    return image;
}

// The app delegate of the renderer asks for it in `applicationDockMenu:`.
static NSMenu *OmappDockMenu;
void *omapp_dock_menu(void) { return (__bridge void *)OmappDockMenu; }

@interface OmappKeyMenu : NSMenu
@end

@implementation OmappKeyMenu
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if ([super performKeyEquivalent:event]) return YES;
    if (self != NSApp.mainMenu || event.type != NSEventTypeKeyDown) return NO;
    NSEventModifierFlags flags = event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
    if (!(flags & NSEventModifierFlagShift) || flags == NSEventModifierFlagShift) return NO;
    // Electron accepts both the shifted symbol and Shift with its base key.
    NSEventModifierFlags layer = flags & NSEventModifierFlagCommand;
    NSString *base = [event charactersByApplyingModifiers:layer];
    NSString *shifted = [event charactersByApplyingModifiers:layer | NSEventModifierFlagShift];
    if (shifted.length != 1 || [shifted isEqual:base.uppercaseString] || [NSCharacterSet.letterCharacterSet characterIsMember:[shifted characterAtIndex:0]]) return NO;
    return [self performSymbol:shifted base:base flags:flags];
}
- (BOOL)performSymbol:(NSString *)symbol base:(NSString *)base flags:(NSEventModifierFlags)flags {
    for (NSMenuItem *item in self.itemArray) {
        if (!item.enabled || (item.hidden && !item.allowsKeyEquivalentWhenHidden)) continue;
        if ([item.submenu isKindOfClass:OmappKeyMenu.class]) {
            if ([(OmappKeyMenu *)item.submenu performSymbol:symbol base:base flags:flags]) return YES;
        } else if ((item.keyEquivalentModifierMask == flags && [item.keyEquivalent isEqual:base]) ||
                   (item.keyEquivalentModifierMask == (flags & ~NSEventModifierFlagShift) && [item.keyEquivalent isEqual:symbol])) {
            return [NSApp sendAction:item.action to:item.target from:item];
        }
    }
    return NO;
}
@end

static NSMenu *OmappMenu(NSArray *template) {
    NSMenu *menu = [[OmappKeyMenu alloc] initWithTitle:@""];
    menu.autoenablesItems = NO;
    NSDictionary *roles = @{ @"about": @"about:", @"hide": @"hide:", @"hideothers": @"hideOtherApplications:", @"unhide": @"unhideAllApplications:", @"delete": @"delete:", @"startspeaking": @"startSpeaking:", @"stopspeaking": @"stopSpeaking:", @"front": @"arrangeInFront:", @"quit": @"terminate:", @"copy": @"copy:", @"paste": @"paste:", @"pasteandmatchstyle": @"pasteAsPlainText:", @"cut": @"cut:", @"selectall": @"selectAll:", @"undo": @"undo:", @"redo": @"redo:", @"minimize": @"performMiniaturize:", @"zoom": @"performZoom:", @"close": @"performClose:", @"togglefullscreen": @"toggleFullScreen:",
        @"toggletabbar": @"toggleTabBar:", @"selectnexttab": @"selectNextTab:", @"selectprevioustab": @"selectPreviousTab:", @"showalltabs": @"toggleTabOverview:", @"mergeallwindows": @"mergeAllWindows:", @"movetabtonewwindow": @"moveTabToNewWindow:", @"showsubstitutions": @"orderFrontSubstitutionsPanel:", @"togglesmartquotes": @"toggleAutomaticQuoteSubstitution:", @"togglesmartdashes": @"toggleAutomaticDashSubstitution:", @"toggletextreplacement": @"toggleAutomaticTextReplacement:", @"togglespellchecker": @"toggleContinuousSpellChecking:", @"clearrecentdocuments": @"clearRecentDocuments:" };
    NSDictionary *keys = @{ @"copy": @"Command+C", @"cut": @"Command+X", @"paste": @"Command+V", @"pasteandmatchstyle": @"Command+V", @"selectall": @"Command+A", @"undo": @"Command+Z", @"redo": @"Command+Shift+Z", @"delete": @"Backspace" };
    OmappNative *owner = OmappNativeOwner();
    for (NSDictionary *description in template) {
        if ([description[@"type"] isEqual:@"separator"]) { [menu addItem:[NSMenuItem separatorItem]]; continue; }
        NSString *role = description[@"role"], *selector = description[@"submenu"] ? nil : roles[role];
        NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:description[@"label"] ?: @"" action:selector.length ? NSSelectorFromString(selector) : @selector(menuAction:) keyEquivalent:@""];
        if (!selector || [role isEqual:@"about"]) { item.target = owner; item.tag = [description[@"click"] integerValue]; }
        NSArray *accelerator = description[@"accelerator"] ? OmappAccelerator(description[@"accelerator"]) : nil;
        if ([accelerator[0] length]) {
            item.keyEquivalent = accelerator[0];
            item.keyEquivalentModifierMask = [accelerator[1] unsignedIntegerValue];
            item.allowsKeyEquivalentWhenHidden = [description[@"acceleratorWorksWhenHidden"] boolValue];
        }
        item.enabled = description[@"enabled"] ? [description[@"enabled"] boolValue] : YES;
        item.hidden = description[@"visible"] ? ![description[@"visible"] boolValue] : NO;
        item.state = [description[@"checked"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
        item.representedObject = description[@"type"];
        if (description[@"toolTip"]) item.toolTip = description[@"toolTip"];
        if (description[@"icon"]) item.image = OmappIcon(description[@"icon"], 32);
        if (@available(macOS 14.4, *)) item.subtitle = description[@"sublabel"];
        if (description[@"accessibilityLabel"]) item.accessibilityLabel = description[@"accessibilityLabel"];
        if (selector && keys[role]) {
            item.target = owner;
            item.action = @selector(keyAction:);
            item.representedObject = @[selector, OmappAccelerator(keys[role])];
        }
        if ([role isEqual:@"services"] && !description[@"submenu"]) { item.submenu = [[NSMenu alloc] initWithTitle:@"Services"]; NSApp.servicesMenu = item.submenu; }
        if (description[@"submenu"]) {
            item.submenu = OmappMenu(description[@"submenu"]);
            item.submenu.title = item.title;
            if ([role isEqual:@"windowmenu"] || [role isEqual:@"window"]) NSApp.windowsMenu = item.submenu;
            if ([role isEqual:@"help"]) NSApp.helpMenu = item.submenu;
        }
        [menu addItem:item];
    }
    return menu;
}

@interface OmappDragSource : NSObject <NSDraggingSource>
@end
@implementation OmappDragSource
- (NSDragOperation)draggingSession:(NSDraggingSession *)session sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    return NSDragOperationCopy;
}
@end

@interface OmappTray : NSView <NSDraggingDestination>
@property(nonatomic, strong) NSStatusItem *item;
@property(nonatomic, strong) NSNumber *trayID;
@property(nonatomic, copy) NSString *guid;
@property(nonatomic, strong) NSMenu *contextMenu;
@property(nonatomic) NSUInteger popupGeneration;
@property(nonatomic) BOOL ignoreDoubleClick;
@end

@implementation OmappTray
- (NSDictionary *)screenBounds {
    NSRect frame = self.window.frame;
    return @{ @"x": @(NSMinX(frame)), @"y": @(NSMaxY(NSScreen.screens.firstObject.frame) - NSMaxY(frame)), @"width": @(NSWidth(frame)), @"height": @(NSHeight(frame)) };
}
- (void)send:(NSString *)name event:(NSEvent *)event {
    NSPoint point = event.window ? [event.window convertPointToScreen:event.locationInWindow] : NSEvent.mouseLocation;
    NSEventModifierFlags flags = event ? event.modifierFlags : NSEvent.modifierFlags;
    NSMutableDictionary *message = [@{ @"type": @"tray", @"id": self.trayID, @"event": name, @"shift": @((flags & NSEventModifierFlagShift) != 0), @"control": @((flags & NSEventModifierFlagControl) != 0), @"alt": @((flags & NSEventModifierFlagOption) != 0), @"meta": @((flags & NSEventModifierFlagCommand) != 0) } mutableCopy];
    if ([name hasSuffix:@"click"]) message[@"bounds"] = self.screenBounds;
    if ([name isEqual:@"click"] || [name hasPrefix:@"mouse-"]) message[@"position"] = @{ @"x": @(floor(point.x)), @"y": @(floor(NSMaxY(NSScreen.screens.firstObject.frame) - point.y)) };
    OmappNativeEmit(message);
}
- (void)showMenu:(NSMenu *)menu {
    if (!menu.numberOfItems || self.item.menu) return;
    self.item.menu = menu;
    [self.item.button performClick:nil];
    self.item.menu = nil;
}
- (void)click:(NSEvent *)event {
    [self send:event.clickCount == 2 && !self.ignoreDoubleClick ? @"double-click" : @"click" event:event];
}
- (void)press:(id)sender {
    [self click:nil];
    [self showMenu:self.contextMenu];
}
- (void)mouseDown:(NSEvent *)event {
    [self send:@"mouse-down" event:event];
    if (self.contextMenu.numberOfItems) {
        [self click:event];
        [self showMenu:self.contextMenu];
    } else [self.item.button highlight:YES];
}
- (void)mouseUp:(NSEvent *)event {
    [self.item.button highlight:NO];
    if (!self.contextMenu.numberOfItems) {
        [self send:@"mouse-up" event:event];
        [self click:event];
    }
}
- (void)rightMouseUp:(NSEvent *)event { [self send:@"right-click" event:event]; }
- (void)mouseEntered:(NSEvent *)event { [self send:@"mouse-enter" event:event]; }
- (void)mouseExited:(NSEvent *)event { [self send:@"mouse-leave" event:event]; }
- (void)mouseMoved:(NSEvent *)event { [self send:@"mouse-move" event:event]; }
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender { [self send:@"drag-enter" event:nil]; return NSDragOperationCopy; }
- (void)draggingExited:(id<NSDraggingInfo>)sender { [self send:@"drag-leave" event:nil]; }
- (void)draggingEnded:(id<NSDraggingInfo>)sender { [self send:@"drag-end" event:nil]; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
    NSPasteboard *board = sender.draggingPasteboard;
    NSArray *urls = [board readObjectsForClasses:@[NSURL.class] options:@{ NSPasteboardURLReadingFileURLsOnlyKey: @YES }];
    id data = urls.count ? [urls valueForKey:@"path"] : [board stringForType:NSPasteboardTypeString];
    if (!data) return NO;
    OmappNativeEmit(@{ @"type": @"tray", @"id": self.trayID, @"event": urls.count ? @"drop-files" : @"drop-text", @"data": data });
    [self send:@"drop" event:nil];
    return YES;
}
@end

// The image operations of nativeImage, which also run on render threads. `out` gets PNG or JPEG bytes, or the
// premultiplied BGRA pixels of `bitmap`, and `size` their width and height.
bool omapp_native_image(const char *argumentsJSON, const uint8_t *bytes, size_t length, uint8_t *(*allocate)(void *, size_t), void *out, size_t size[2]) {
    @autoreleasepool {
        NSDictionary *args = OmappValue(argumentsJSON);
        NSString *kind = args[@"op"];
        NSData *data = [kind isEqual:@"fileIcon"] ? [NSWorkspace.sharedWorkspace iconForFile:args[@"path"]].TIFFRepresentation : [NSData dataWithBytesNoCopy:(void *)bytes length:length freeWhenDone:NO];
        size_t width = [args[@"width"] unsignedLongValue], height = [args[@"height"] unsignedLongValue];
        CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
        CGImageRef image = NULL;
        NSData *encoded = nil;
        if ([kind isEqual:@"fromBitmap"]) {
            CGContextRef context = data.length >= width * height * 4 ? CGBitmapContextCreate((void *)data.bytes, width, height, 8, width * 4, space, kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little) : NULL;
            if (context) { image = CGBitmapContextCreateImage(context); CGContextRelease(context); }
        } else {
            CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
            if (source) { image = CGImageSourceCreateImageAtIndex(source, 0, NULL); CFRelease(source); }
        }
        if (image && [kind isEqual:@"crop"]) {
            CGImageRef cropped = CGImageCreateWithImageInRect(image, CGRectMake([args[@"x"] doubleValue], [args[@"y"] doubleValue], width, height));
            CGImageRelease(image);
            image = cropped;
        } else if (image && ([kind isEqual:@"resize"] || [kind isEqual:@"bitmap"])) {
            if ([kind isEqual:@"bitmap"]) { width = CGImageGetWidth(image); height = CGImageGetHeight(image); }
            CGContextRef context = width && height ? CGBitmapContextCreate(NULL, width, height, 8, width * 4, space, kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little) : NULL;
            if (context) {
                CGContextSetInterpolationQuality(context, kCGInterpolationHigh);
                CGContextDrawImage(context, CGRectMake(0, 0, width, height), image);
                CGImageRelease(image);
                image = CGBitmapContextCreateImage(context);
                if ([kind isEqual:@"bitmap"]) encoded = [NSData dataWithBytes:CGBitmapContextGetData(context) length:width * height * 4];
                CGContextRelease(context);
            }
        }
        CGColorSpaceRelease(space);
        if (!image) return false;
        size[0] = CGImageGetWidth(image);
        size[1] = CGImageGetHeight(image);
        if (!encoded) {
            NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:image];
            encoded = [kind isEqual:@"jpeg"] ? [rep representationUsingType:NSBitmapImageFileTypeJPEG properties:@{ NSImageCompressionFactor: @([args[@"quality"] doubleValue] / 100) }] : [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        }
        CGImageRelease(image);
        uint8_t *target = encoded ? allocate(out, encoded.length) : NULL;
        if (target) memcpy(target, encoded.bytes, encoded.length);
        return target;
    }
}

char *omapp_native_call(const char *operation, const char *argumentsJSON) {
    NSString *op = OmappString(operation);
    id args = OmappValue(argumentsJSON);
    id result = [NSNull null];
    // The height of a standard title bar, which the main script reads before the native window exists.
    if ([op isEqualToString:@"window.titleBar"]) return strdup(OmappJSON(@{ @"value": @(400 - NSHeight([NSWindow contentRectForFrameRect:NSMakeRect(0, 0, 400, 400) styleMask:NSWindowStyleMaskTitled])) }).UTF8String);
    // Each tick of main polls, so an empty queue answers without JSON work. The lock makes it safe on any thread.
    if ([op isEqualToString:@"poll"]) {
        os_unfair_lock_lock(&OmappEventsLock);
        NSArray *events = OmappEvents;
        OmappEvents = nil;
        os_unfair_lock_unlock(&OmappEventsLock);
        return strdup(events ? OmappJSON(@{ @"value": events }).UTF8String : "{\"value\":[]}");
    }
    if (![NSThread isMainThread]) return strdup("{\"error\":\"Native desktop APIs require the main thread\"}");
    if (([op hasPrefix:@"dialog."] || [op hasPrefix:@"menu."] || [op hasPrefix:@"shortcut."] || [op hasPrefix:@"tray."]) && !NSApp) return strdup("{\"error\":\"This operation requires a native app on the main thread\"}");
    if ([op isEqualToString:@"app.singleInstance"]) {
        OmappNative *owner = OmappNativeOwner();
        if (owner.lockFD >= 0) result = @YES;
        else {
            NSData *identifier = [args[@"id"] dataUsingEncoding:NSUTF8StringEncoding];
            unsigned char digest[CC_SHA256_DIGEST_LENGTH];
            CCHmac(kCCHmacAlgSHA256, "omapp-instance", sizeof("omapp-instance"), identifier.bytes, identifier.length, digest);
            NSMutableString *name = [NSMutableString stringWithString:@"org.omapp.instance."];
            for (size_t i = 0; i < sizeof(digest); i++) [name appendFormat:@"%02x", digest[i]];
            if (owner.instanceNotice) [[NSDistributedNotificationCenter defaultCenter] removeObserver:owner name:owner.instanceNotice object:nil];
            owner.instanceNotice = name;
            [[NSDistributedNotificationCenter defaultCenter] addObserver:owner selector:@selector(secondInstance:) name:name object:nil suspensionBehavior:NSNotificationSuspensionBehaviorDeliverImmediately];
            NSString *path = [NSTemporaryDirectory() stringByAppendingPathComponent:name];
            int fd = open(path.fileSystemRepresentation, O_CREAT | O_RDWR | O_CLOEXEC | O_NOFOLLOW, 0600);
            if (fd < 0) return strdup("{\"error\":\"Cannot open application instance lock\"}");
            if (flock(fd, LOCK_EX | LOCK_NB) == 0) { owner.lockFD = fd; result = @YES; }
            else {
                int failure = errno; close(fd);
                if (failure != EWOULDBLOCK) return strdup("{\"error\":\"Cannot lock application instance\"}");
                [[NSDistributedNotificationCenter defaultCenter] postNotificationName:name object:nil userInfo:@{ @"message": OmappJSON(args) } deliverImmediately:YES];
                result = @NO;
            }
        }
    } else if ([op isEqualToString:@"app.releaseInstance"]) {
        OmappNative *owner = OmappNativeOwner();
        if (owner.lockFD >= 0) { flock(owner.lockFD, LOCK_UN); close(owner.lockFD); owner.lockFD = -1; }
    }
    else if ([op isEqualToString:@"power.init"]) {
        OmappNativeOwner();
        OmappPowerObserved = YES;
    }
    else if ([op isEqualToString:@"power.idle"]) result = @(CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType));
    else if ([op isEqualToString:@"power.thermal"]) result = @[@"nominal", @"fair", @"serious", @"critical"][MIN(3, MAX(0, NSProcessInfo.processInfo.thermalState))];
    else if ([op isEqualToString:@"power.battery"]) {
        CFTypeRef info = IOPSCopyPowerSourcesInfo();
        result = @((BOOL)(info && CFEqual(IOPSGetProvidingPowerSourceType(info), CFSTR(kIOPSBatteryPowerValue))));
        if (info) CFRelease(info);
    }
    else if ([op hasPrefix:@"tray."]) {
        static NSMutableDictionary<NSNumber *, OmappTray *> *trays;
        NSNumber *identifier = args[@"id"];
        OmappTray *tray = trays[identifier];
        if (![op isEqual:@"tray.create"] && !tray) return strdup("{\"error\":\"Tray is destroyed\"}");
        if ([op isEqual:@"tray.create"] || [op isEqual:@"tray.image"] || [op isEqual:@"tray.pressedImage"]) {
            NSImage *image = OmappIcon(args[@"image"], 18);
            if ([args[@"image"] length] && !image) return strdup("{\"error\":\"Cannot load the tray image\"}");
            if ([op isEqual:@"tray.create"]) {
                NSString *guid = args[@"guid"];
                if (guid && ![[NSUUID alloc] initWithUUIDString:guid]) return strdup("{\"error\":\"Invalid tray GUID\"}");
                if (tray) return strdup("{\"error\":\"Tray already exists\"}");
                NSStatusItem *item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
                if (!item.button) return strdup("{\"error\":\"Cannot create a status bar item\"}");
                tray = [[OmappTray alloc] initWithFrame:item.button.bounds];
                tray.item = item;
                tray.trayID = identifier;
                tray.guid = guid;
                if (guid) item.autosaveName = guid;
                tray.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
                [item.button addSubview:tray];
                [tray addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingInVisibleRect | NSTrackingActiveAlways | NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved owner:tray userInfo:nil]];
                [tray registerForDraggedTypes:@[NSPasteboardTypeFileURL, NSPasteboardTypeString]];
                item.button.target = tray;
                item.button.action = @selector(press:);
                if (!trays) trays = [NSMutableDictionary new];
                trays[identifier] = tray;
            }
            if ([op isEqual:@"tray.pressedImage"]) {
                [tray.item.button setButtonType:NSButtonTypeMomentaryChange];
                tray.item.button.alternateImage = image;
            } else tray.item.button.image = image;
        } else if ([op isEqual:@"tray.destroy"]) {
            [tray.item.menu cancelTracking];
            [NSStatusBar.systemStatusBar removeStatusItem:tray.item];
            [tray removeFromSuperview];
            tray.item = nil;
            [trays removeObjectForKey:identifier];
        } else if ([op isEqual:@"tray.menu"]) {
            tray.contextMenu = args[@"template"] == NSNull.null ? nil : OmappMenu(args[@"template"]);
        } else if ([op isEqual:@"tray.popup"]) {
            NSMenu *menu = args[@"template"] == NSNull.null ? tray.contextMenu : OmappMenu(args[@"template"]);
            NSUInteger generation = ++tray.popupGeneration;
            OmappLater(^{
                if (tray.item && tray.popupGeneration == generation) [tray showMenu:menu];
                OmappNativeEmit(@{ @"type": @"tray", @"id": identifier, @"request": args[@"request"] });
            });
        } else if ([op isEqual:@"tray.close"]) {
            tray.popupGeneration++;
            [tray.item.menu cancelTracking];
        } else if ([op isEqual:@"tray.toolTip"]) tray.toolTip = args[@"text"];
        else if ([op isEqual:@"tray.title"]) {
            NSStatusBarButton *button = tray.item.button;
            button.title = args[@"text"];
            button.imagePosition = button.title.length ? NSImageLeft : NSImageOnly;
            CGFloat size = NSFont.systemFontSize;
            NSString *font = args[@"fontType"];
            button.font = [font isEqual:@"monospaced"] ? [NSFont monospacedSystemFontOfSize:size weight:NSFontWeightRegular] : [font isEqual:@"monospacedDigit"] ? [NSFont monospacedDigitSystemFontOfSize:size weight:NSFontWeightRegular] : [NSFont systemFontOfSize:size];
        } else if ([op isEqual:@"tray.getTitle"]) result = tray.item.button.title;
        else if ([op isEqual:@"tray.guid"]) result = tray.guid ?: NSNull.null;
        else if ([op isEqual:@"tray.ignoreDoubleClick"]) tray.ignoreDoubleClick = [args[@"ignore"] boolValue];
        else if ([op isEqual:@"tray.getIgnoreDoubleClick"]) result = @(tray.ignoreDoubleClick);
        else if ([op isEqual:@"tray.bounds"]) result = tray.screenBounds;
    } else if ([op isEqualToString:@"power.block"]) {
        IOPMAssertionID assertion = 0;
        if (IOPMAssertionCreateWithName([args boolValue] ? kIOPMAssertionTypePreventUserIdleDisplaySleep : kIOPMAssertionTypePreventUserIdleSystemSleep, kIOPMAssertionLevelOn, (__bridge CFStringRef)NSProcessInfo.processInfo.processName, &assertion) != kIOReturnSuccess) return strdup("{\"error\":\"Cannot start the power save blocker\"}");
        result = @(assertion);
    } else if ([op isEqualToString:@"power.unblock"]) IOPMAssertionRelease([args unsignedIntValue]);
    else if ([op isEqualToString:@"menu.set"]) NSApp.mainMenu = args == [NSNull null] ? nil : OmappMenu(args);
    else if ([op isEqualToString:@"app.dockMenu"]) OmappDockMenu = args == [NSNull null] ? nil : OmappMenu(args);
    else if ([op isEqualToString:@"menu.popup"]) {
        NSMenu *menu = OmappMenu(args[@"template"]);
        NSNumber *handle = args[@"window"];
        NSView *view = handle ? ((__bridge NSView *)(void *)(uintptr_t)handle.unsignedLongLongValue).window.contentView : NSApp.keyWindow.contentView;
        // Without a window, the menu opens at the mouse, in screen coordinates.
        NSPoint point = !view ? NSEvent.mouseLocation : args[@"x"] && args[@"y"] ? NSMakePoint([args[@"x"] doubleValue], [args[@"y"] doubleValue]) : [view convertPoint:view.window.mouseLocationOutsideOfEventStream fromView:nil];
        if (view && !view.isFlipped && args[@"y"]) point.y = view.bounds.size.height - point.y;
        NSNumber *request = args[@"request"];
        NSInteger index = args[@"positioningItem"] ? [args[@"positioningItem"] integerValue] : -1;
        menu.minimumWidth = [args[@"minWidth"] doubleValue];
        OmappLater(^{
            [menu popUpMenuPositioningItem:index >= 0 && index < menu.numberOfItems ? [menu itemAtIndex:index] : nil atLocation:point inView:view];
            OmappNativeEmit(@{ @"type": @"popup", @"id": request });
        });
    } else if ([op isEqualToString:@"shortcut.register"]) {
        NSArray *accelerator = OmappAccelerator(args[@"accelerator"]);
        if (!accelerator) return strdup("{\"error\":\"Unsupported shortcut accelerator\"}");
        if ([accelerator[2] intValue] < 0) return strdup("{\"value\":false}");
        NSUInteger flags = [accelerator[1] unsignedIntegerValue] | ([accelerator[3] boolValue] ? NSEventModifierFlagShift : 0);
        UInt32 modifiers = (flags & NSEventModifierFlagCommand ? cmdKey : 0) | (flags & NSEventModifierFlagControl ? controlKey : 0) | (flags & NSEventModifierFlagOption ? optionKey : 0) | (flags & NSEventModifierFlagShift ? shiftKey : 0);
        EventHotKeyRef hotkey = NULL;
        EventHotKeyID key = { 'omap', [args[@"id"] unsignedIntValue] };
        OmappNative *owner = OmappNativeOwner();
        OSStatus status = RegisterEventHotKey([accelerator[2] unsignedIntValue], modifiers, key, GetApplicationEventTarget(), 0, &hotkey);
        if (status == noErr) owner.hotkeys[args[@"id"]] = [NSValue valueWithPointer:hotkey];
        result = @(status == noErr);
    } else if ([op isEqualToString:@"shortcut.unregister"]) {
        NSValue *hotkey = OmappNativeOwner().hotkeys[args];
        if (hotkey) { UnregisterEventHotKey(hotkey.pointerValue); [OmappNativeOwner().hotkeys removeObjectForKey:args]; }
    } else if ([op isEqualToString:@"clipboard.readText"]) result = [[NSPasteboard generalPasteboard] stringForType:NSPasteboardTypeString] ?: @"";
    else if ([op isEqualToString:@"clipboard.readHTML"]) result = [[NSPasteboard generalPasteboard] stringForType:NSPasteboardTypeHTML] ?: @"";
    else if ([op isEqualToString:@"clipboard.read"]) result = [[[NSPasteboard generalPasteboard] dataForType:args] base64EncodedStringWithOptions:0] ?: @"";
    else if ([op isEqualToString:@"clipboard.formats"]) result = [NSPasteboard generalPasteboard].types ?: @[];
    else if ([op isEqualToString:@"clipboard.write"]) {
        NSPasteboard *board = [NSPasteboard generalPasteboard];
        [board clearContents];
        for (NSString *type in args) [board setData:[[NSData alloc] initWithBase64EncodedString:args[type] options:0] forType:type];
    } else if ([op isEqualToString:@"clipboard.clear"]) [[NSPasteboard generalPasteboard] clearContents];
    else if ([op isEqualToString:@"shell.openExternal"]) {
        NSURL *url = [NSURL URLWithString:args];
        if (!url) return strdup("{\"error\":\"Unsupported external URL scheme\"}");
        result = @([[NSWorkspace sharedWorkspace] openURL:url]);
    } else if ([op isEqualToString:@"shell.trash"]) {
        NSError *error;
        if (![[NSFileManager defaultManager] trashItemAtURL:[NSURL fileURLWithPath:args] resultingItemURL:nil error:&error]) return strdup(OmappJSON(@{ @"error": error.localizedDescription ?: @"Cannot move the item to the trash" }).UTF8String);
    } else if ([op isEqualToString:@"shell.beep"]) NSBeep(); else if ([op isEqualToString:@"shell.openPath"]) result = @([[NSWorkspace sharedWorkspace] openURL:[NSURL fileURLWithPath:args]]);
    else if ([op isEqualToString:@"shell.showItemInFolder"]) {
        NSURL *url = [NSURL fileURLWithPath:args];
        if (!url) return strdup("{\"error\":\"Expected a file path\"}");
        [[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:@[url]];
    }
    else if ([op isEqualToString:@"theme.get"]) {
        OmappNativeOwner();
        uint32_t state = omapp_theme_state();
        result = @{ @"themeSource": OmappThemeSource, @"shouldUseDarkColors": @((BOOL)((state & 1) != 0)),
            @"shouldUseHighContrastColors": @((BOOL)((state & 2) != 0)), @"shouldUseInvertedColorScheme": @((BOOL)((state & 4) != 0)),
            @"shouldUseDarkColorsForSystemIntegratedUI": @((BOOL)((state & 1) != 0)), @"inForcedColorsMode": @NO,
            @"prefersReducedTransparency": @((BOOL)((state & 8) != 0)), @"shouldDifferentiateWithoutColor": @((BOOL)((state & 16) != 0)) };
    }
    else if ([op isEqualToString:@"theme.set"]) {
        OmappNative *owner = OmappNativeOwner();
        OmappThemeSource = [args copy];
        NSApp.appearance = [args isEqual:@"system"] ? nil : [NSAppearance appearanceNamed:[args isEqual:@"dark"] ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
        [owner themeChanged:nil];
    }
    else if ([op isEqualToString:@"safeStorage.async"]) {
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            NSDictionary *reply = OmappSecureStorage(args[@"op"], args[@"data"]);
            OmappNativeEmit(@{ @"type": @"reply", @"id": args[@"async"], @"value": reply });
        });
    } else if ([op hasPrefix:@"safeStorage."]) return strdup(OmappJSON(OmappSecureStorage(op, args)).UTF8String);
    else if ([op isEqualToString:@"notification.show"]) {
        if (!NSBundle.mainBundle.bundleIdentifier) return strdup("{\"error\":\"Notifications require an app bundle identifier\"}");
        UNUserNotificationCenter *center = [UNUserNotificationCenter currentNotificationCenter];
        center.delegate = OmappNativeOwner();
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = args[@"title"] ?: @"";
        content.body = args[@"body"] ?: @"";
        content.subtitle = args[@"subtitle"] ?: @"";
        if (![args[@"silent"] boolValue]) content.sound = [args[@"sound"] length] ? [UNNotificationSound soundNamed:args[@"sound"]] : [UNNotificationSound defaultSound];
        NSString *identifier = args[@"id"] ?: NSUUID.UUID.UUIDString;
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge completionHandler:^(BOOL granted, NSError *error) {
            if (!granted || error) { OmappNativeEmit(@{ @"type": @"notification", @"id": identifier, @"event": @"failed", @"error": error.localizedDescription ?: @"Notification permission denied" }); return; }
            [center addNotificationRequest:[UNNotificationRequest requestWithIdentifier:identifier content:content trigger:nil] withCompletionHandler:^(NSError *failure) {
                OmappNativeEmit(failure ? @{ @"type": @"notification", @"id": identifier, @"event": @"failed", @"error": failure.localizedDescription } : @{ @"type": @"notification", @"id": identifier, @"event": @"show" });
            }];
        }];
        result = identifier;
    } else if ([op isEqualToString:@"notification.close"]) [[UNUserNotificationCenter currentNotificationCenter] removeDeliveredNotificationsWithIdentifiers:@[args]];
    else if ([op isEqualToString:@"app.protocolClient"]) {
        NSURL *application = NSBundle.mainBundle.bundleURL;
        if ([args[@"action"] isEqual:@"is"]) result = @([[NSWorkspace.sharedWorkspace URLForApplicationToOpenURL:[NSURL URLWithString:[args[@"scheme"] stringByAppendingString:@"://x"]]] isEqual:application]);
        else if ([application.pathExtension isEqual:@"app"]) { [NSWorkspace.sharedWorkspace setDefaultApplicationAtURL:application toOpenURLsWithScheme:args[@"scheme"] completionHandler:^(__unused NSError *error) {}]; result = @YES; }
        else result = @NO;
    } else if ([op isEqualToString:@"screen.displays"]) {
        NSMutableArray *displays = [NSMutableArray new];
        CGFloat top = NSMaxY(NSScreen.screens.firstObject.frame);
        NSDictionary *(^rect)(NSRect) = ^NSDictionary *(NSRect frame) { return @{ @"x": @(frame.origin.x), @"y": @(top - NSMaxY(frame)), @"width": @(frame.size.width), @"height": @(frame.size.height) }; };
        // The renderer reads the same switch, like Chrome's `--force-device-scale-factor`.
        const char *forced = getenv("OMAPP_FORCE_DEVICE_SCALE_FACTOR");
        double forcedScale = forced ? atof(forced) : 0;
        for (NSScreen *screen in NSScreen.screens) {
            CGDirectDisplayID display = [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
            NSInteger frequency = 0;
            if (@available(macOS 12.0, *)) frequency = screen.maximumFramesPerSecond;
            [displays addObject:@{ @"id": @(display), @"label": screen.localizedName ?: @"", @"bounds": rect(screen.frame), @"workArea": rect(screen.visibleFrame), @"size": @{ @"width": @(screen.frame.size.width), @"height": @(screen.frame.size.height) }, @"workAreaSize": @{ @"width": @(screen.visibleFrame.size.width), @"height": @(screen.visibleFrame.size.height) }, @"scaleFactor": @(forcedScale > 0 ? forcedScale : screen.backingScaleFactor), @"rotation": @((NSInteger)CGDisplayRotation(display)), @"internal": @((BOOL)CGDisplayIsBuiltin(display)), @"monochrome": @NO, @"accelerometerSupport": @"unknown", @"touchSupport": @"unknown", @"colorDepth": @(NSBitsPerPixelFromDepth(screen.depth)), @"depthPerComponent": @(NSBitsPerSampleFromDepth(screen.depth)), @"colorSpace": screen.colorSpace.localizedName ?: @"", @"displayFrequency": @(frequency), @"detected": @YES }];
        }
        result = displays;
    } else if ([op isEqualToString:@"screen.cursor"]) {
        NSPoint point = NSEvent.mouseLocation;
        result = @{ @"x": @(floor(point.x)), @"y": @(floor(NSMaxY(NSScreen.screens.firstObject.frame) - point.y)) };
    }
    else if ([op isEqualToString:@"prefs.color"]) {
        if ([NSColor respondsToSelector:NSSelectorFromString(args)]) {
            NSColor *color = [[NSColor valueForKey:args] colorUsingColorSpace:NSColorSpace.deviceRGBColorSpace];
            CGFloat parts[4] = { 0 };
            [color getRed:&parts[0] green:&parts[1] blue:&parts[2] alpha:&parts[3]];
            NSMutableString *hex = [NSMutableString stringWithString:@"#"];
            for (int i = 0; i < 4; i++) [hex appendFormat:@"%02X", (int)lround(MIN(1, MAX(0, parts[i])) * 255)];
            result = color ? hex : @"";
        }
    } else if ([op isEqualToString:@"prefs.appearance"]) {
        NSAppearanceName name = [NSApp.effectiveAppearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]];
        result = [name isEqual:NSAppearanceNameDarkAqua] ? @"dark" : [name isEqual:NSAppearanceNameAqua] ? @"light" : @"unknown";
    } else if ([op isEqualToString:@"prefs.animation"]) {
        BOOL reduce = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
        result = @{ @"shouldRenderRichAnimation": @(!reduce), @"scrollAnimationsEnabledBySystem": @([NSUserDefaults.standardUserDefaults boolForKey:@"NSScrollAnimationEnabled"]), @"prefersReducedMotion": @(reduce) };
    } else if ([op isEqualToString:@"prefs.swipe"]) result = @(NSEvent.isSwipeTrackingFromScrollEventsEnabled);
    else if ([op isEqualToString:@"prefs.trusted"]) result = @(AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)@{ (__bridge id)kAXTrustedCheckOptionPrompt: @([args boolValue]) }));
    else if ([op isEqualToString:@"window.dragFiles"]) {
        NSView *view = nil;
        uintptr_t handle = [args[@"window"] unsignedLongLongValue];
        for (NSWindow *candidate in NSApp.windows) {
            if ((uintptr_t)(__bridge void *)candidate.contentView == handle) {
                view = candidate.contentView;
                break;
            }
        }
        NSWindow *window = view.window;
        if (window && (NSEvent.pressedMouseButtons & 1)) {
            NSPoint location = window.mouseLocationOutsideOfEventStream;
            NSPoint point = [view convertPoint:location fromView:nil];
            NSImage *icon = OmappIcon(args[@"icon"], 128);
            NSMutableArray *items = [NSMutableArray array];
            for (NSString *path in args[@"files"]) {
                NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:[NSURL fileURLWithPath:path]];
                NSImage *image = icon ?: [NSWorkspace.sharedWorkspace iconForFile:path];
                [item setDraggingFrame:NSMakeRect(point.x - image.size.width / 2, point.y - image.size.height / 2, image.size.width, image.size.height) contents:image];
                [items addObject:item];
            }
            NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDragged location:location modifierFlags:NSEvent.modifierFlags timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1];
            static OmappDragSource *source;
            if (!source) source = [OmappDragSource new];
            [view beginDraggingSessionWithItems:items event:event source:source];
        }
    } else if ([op isEqualToString:@"desktop.sources"]) {
        if (@available(macOS 14, *)) OmappSources(args);
        else return strdup("{\"error\":\"Desktop capture requires macOS 14 or later\"}");
    } else if ([op isEqualToString:@"prefs.media"] || [op isEqualToString:@"prefs.askMedia"]) {
        // Load AVFoundation and LocalAuthentication only on first use to avoid startup costs.
        dlopen("/System/Library/Frameworks/AVFoundation.framework/AVFoundation", RTLD_LAZY);
        BOOL ask = [op isEqualToString:@"prefs.askMedia"];
        NSString *type = ask ? args[@"type"] : args, *media = [type isEqual:@"camera"] ? @"vide" : @"soun", *key = [type isEqual:@"camera"] ? @"NSCameraUsageDescription" : @"NSMicrophoneUsageDescription";
        Class device = NSClassFromString(@"AVCaptureDevice");
        if ([type isEqual:@"screen"]) {
            result = @"granted";
            if (@available(macOS 10.15, *)) result = CGPreflightScreenCaptureAccess() ? @"granted" : @"denied";
        } else if (!ask) result = @[@"not-determined", @"restricted", @"denied", @"granted"][MIN(3, MAX(0, [device authorizationStatusForMediaType:media]))];
        // MacOS kills an app that asks for camera or microphone access without a usage description in its Info.plist.
        else if (!NSBundle.mainBundle.infoDictionary[key]) return strdup(OmappJSON(@{ @"error": [NSString stringWithFormat:@"askForMediaAccess() needs %@ in the app's Info.plist", key] }).UTF8String);
        else [device requestAccessForMediaType:media completionHandler:^(BOOL granted) { OmappNativeEmit(@{ @"type": @"reply", @"id": args[@"async"], @"value": @(granted) }); }];
    } else if ([op isEqualToString:@"prefs.touchID"] || [op isEqualToString:@"prefs.promptTouchID"]) {
        dlopen("/System/Library/Frameworks/LocalAuthentication.framework/LocalAuthentication", RTLD_LAZY);
        LAContext *context = [NSClassFromString(@"LAContext") new];
        if ([op isEqualToString:@"prefs.touchID"]) {
            result = @NO;
            if (@available(macOS 10.13.2, *)) result = @([context canEvaluatePolicy:LAPolicyDeviceOwnerAuthenticationWithBiometrics error:nil] && context.biometryType == LABiometryTypeTouchID);
        } else [context evaluatePolicy:LAPolicyDeviceOwnerAuthentication localizedReason:args[@"reason"] reply:^(BOOL success, NSError *error) {
            // The prompt ends when its context is freed, so the reply keeps it.
            (void)context;
            OmappNativeEmit(@{ @"type": @"reply", @"id": args[@"async"], @"value": success ? @YES : error.localizedDescription ?: @"Authentication failed" });
        }];
    } else if ([op isEqualToString:@"prefs.getDefault"]) {
        NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
        NSString *key = args[@"key"], *type = args[@"type"];
        if ([type isEqual:@"string"]) result = [defaults stringForKey:key] ?: @"";
        else if ([type isEqual:@"boolean"]) result = @([defaults boolForKey:key]);
        else if ([type isEqual:@"integer"]) result = @([defaults integerForKey:key]);
        else if ([type isEqual:@"float"]) result = @([defaults floatForKey:key]);
        else if ([type isEqual:@"double"]) result = @([defaults doubleForKey:key]);
        else if ([type isEqual:@"url"]) result = [defaults URLForKey:key].absoluteString ?: @"";
        else {
            id value = [type isEqual:@"array"] ? [defaults arrayForKey:key] ?: @[] : [defaults dictionaryForKey:key] ?: @{};
            // Dates and data in defaults are not JSON, and NSJSONSerialization throws on them.
            if ([NSJSONSerialization isValidJSONObject:value]) result = value;
        }
    } else if ([op isEqualToString:@"prefs.setDefault"] || [op isEqualToString:@"prefs.registerDefaults"]) {
        BOOL set = [op isEqualToString:@"prefs.setDefault"], url = set && [args[@"type"] isEqual:@"url"];
        id value = url ? [NSURL URLWithString:args[@"value"]] : set ? args[@"value"] : args;
        // NSUserDefaults throws on values that are not property lists, like JSON null.
        if (!value || (!url && ![NSPropertyListSerialization propertyList:value isValidForFormat:NSPropertyListBinaryFormat_v1_0])) return strdup(OmappJSON(@{ @"error": set ? [@"Unable to convert value to: " stringByAppendingString:args[@"type"]] : @"Invalid user defaults" }).UTF8String);
        if (!set) [NSUserDefaults.standardUserDefaults registerDefaults:value];
        else if (url) [NSUserDefaults.standardUserDefaults setURL:value forKey:args[@"key"]];
        else [NSUserDefaults.standardUserDefaults setObject:value forKey:args[@"key"]];
    } else if ([op hasPrefix:@"prefs.subscribe"] || [op isEqualToString:@"prefs.unsubscribe"] || [op isEqualToString:@"prefs.post"]) {
        static NSMutableDictionary *observers;
        observers = observers ?: [NSMutableDictionary new];
        NSArray *entry = [op isEqualToString:@"prefs.unsubscribe"] ? observers[args] : nil;
        NSDictionary *options = [args isKindOfClass:NSDictionary.class] ? args : nil;
        NSString *kind = options[@"center"];
        NSNotificationCenter *center = [kind isEqual:@"local"] ? NSNotificationCenter.defaultCenter : [kind isEqual:@"workspace"] ? NSWorkspace.sharedWorkspace.notificationCenter : NSDistributedNotificationCenter.defaultCenter;
        id name = options[@"name"] == NSNull.null ? nil : options[@"name"];
        if ([op isEqualToString:@"prefs.unsubscribe"]) {
            [entry[0] removeObserver:entry[1]];
            [observers removeObjectForKey:args];
        } else if ([op isEqualToString:@"prefs.post"]) {
            NSDictionary *info = [kind isEqual:@"workspace"] ? nil : args[@"userInfo"];
            if (info && ![NSPropertyListSerialization propertyList:info isValidForFormat:NSPropertyListBinaryFormat_v1_0]) return strdup("{\"error\":\"Invalid notification user info\"}");
            if ([kind isEqual:@"distributed"]) [(NSDistributedNotificationCenter *)center postNotificationName:name object:nil userInfo:info deliverImmediately:[args[@"deliverImmediately"] boolValue]];
            else [center postNotificationName:name object:nil userInfo:info];
        } else {
            NSNumber *identifier = args[@"id"];
            observers[identifier] = @[center, [center addObserverForName:name object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *notice) {
                // Dates and data in user info are not JSON.
                NSDictionary *info = [NSJSONSerialization isValidJSONObject:notice.userInfo ?: @{}] ? notice.userInfo ?: @{} : @{};
                OmappNativeEmit(@{ @"type": @"notice", @"id": identifier, @"name": notice.name, @"userInfo": info, @"object": [notice.object isKindOfClass:NSString.class] ? notice.object : @"" });
            }]];
        }
    } else if ([op isEqualToString:@"prefs.removeDefault"]) [NSUserDefaults.standardUserDefaults removeObjectForKey:args];
    else if ([op isEqualToString:@"app.badge"]) NSApp.dockTile.badgeLabel = [args length] ? args : nil;
    else if ([op isEqualToString:@"app.progress"]) {
        NSDockTile *tile = NSApp.dockTile;
        OmappDockProgress *bar = tile.contentView.subviews.lastObject;
        if ([args doubleValue] < 0) tile.contentView = nil;
        else {
            if (![bar isKindOfClass:OmappDockProgress.class]) {
                NSImageView *icon = [[NSImageView alloc] initWithFrame:NSMakeRect(0, 0, tile.size.width, tile.size.height)];
                icon.image = NSApp.applicationIconImage;
                bar = [[OmappDockProgress alloc] initWithFrame:NSMakeRect(0, 0, tile.size.width, 15)];
                [icon addSubview:bar];
                tile.contentView = icon;
            }
            bar.value = MIN([args doubleValue], 1);
        }
        [tile display];
    }
    else if ([op isEqualToString:@"app.locale"]) result = @{ @"system": [[NSLocale.currentLocale.localeIdentifier componentsSeparatedByString:@"@"][0] stringByReplacingOccurrencesOfString:@"_" withString:@"-"], @"languages": NSLocale.preferredLanguages };
    else if ([op isEqualToString:@"app.hidden"]) { if ([args boolValue]) [NSApp hide:nil]; else [NSApp unhide:nil]; }
    else if ([op isEqualToString:@"app.protocolApp"]) {
        NSURL *url = [NSURL URLWithString:args], *application = url ? [NSWorkspace.sharedWorkspace URLForApplicationToOpenURL:url] : nil;
        NSString *name = [NSFileManager.defaultManager displayNameAtPath:application.path ?: @""];
        if (application) result = @{ @"name": [name.pathExtension isEqual:@"app"] ? name.stringByDeletingPathExtension : name, @"path": application.path };
    }
    // The system counts the calls of each process, so the caller sends only changes.
    else if ([op isEqualToString:@"app.secureInput"]) { if ([args boolValue]) EnableSecureEventInput(); else DisableSecureEventInput(); }
    else if ([op isEqualToString:@"app.recentDocuments"]) result = [NSDocumentController.sharedDocumentController.recentDocumentURLs valueForKey:@"path"];
    else if ([op isEqualToString:@"app.gpu"]) {
        // Load Metal only on first use to avoid startup costs.
        void *metal = dlopen("/System/Library/Frameworks/Metal.framework/Metal", RTLD_LAZY);
        id (*create)(void) = metal ? (id (*)(void))dlsym(metal, "MTLCreateSystemDefaultDevice") : NULL;
        id device = create ? create() : nil;
        char model[256] = "";
        size_t size = sizeof(model);
        sysctlbyname("hw.model", model, &size, NULL, 0);
        result = @{ @"device": [device valueForKey:@"name"] ?: @"", @"model": @(model) };
    }
    else if ([op isEqualToString:@"menu.action"]) [NSApp sendAction:NSSelectorFromString(args) to:nil from:nil];
    else if ([op isEqualToString:@"app.state"]) result = @{ @"hidden": @(NSApp.isHidden), @"active": @(NSApp.isActive) };
    else if ([op isEqualToString:@"app.attention"]) result = @([NSApp requestUserAttention:[args isEqual:@"critical"] ? NSCriticalRequest : NSInformationalRequest]);
    else if ([op isEqualToString:@"app.emojiPanel"]) [NSApp orderFrontCharacterPalette:nil];
    else if ([op isEqualToString:@"app.recentDocument"]) {
        if (args == NSNull.null) [NSDocumentController.sharedDocumentController clearRecentDocuments:nil];
        else [NSDocumentController.sharedDocumentController noteNewRecentDocumentURL:[NSURL fileURLWithPath:args]];
    }
    else if ([op isEqualToString:@"app.cancelAttention"]) [NSApp cancelUserAttentionRequest:[args integerValue]];
    else if ([op isEqualToString:@"app.downloadFinished"]) [[NSDistributedNotificationCenter defaultCenter] postNotificationName:@"com.apple.DownloadFileFinished" object:[args stringByResolvingSymlinksInPath]];
    else if ([op isEqualToString:@"app.icon"]) {
        NSImage *image = OmappIcon(args, CGFLOAT_MAX);
        if ([args length] && !image) return strdup("{\"error\":\"Cannot load the icon image\"}");
        NSApp.applicationIconImage = image;
        if (NSApp.dockTile.contentView) { ((NSImageView *)NSApp.dockTile.contentView).image = NSApp.applicationIconImage; [NSApp.dockTile display]; }
    } else if ([op isEqualToString:@"app.about"]) {
        if (args == [NSNull null]) [NSApp orderFrontStandardAboutPanelWithOptions:OmappAboutOptions ?: @{}];
        else {
            NSMutableDictionary *options = [NSMutableDictionary new];
            NSDictionary *keys = @{ @"applicationName": NSAboutPanelOptionApplicationName, @"applicationVersion": NSAboutPanelOptionApplicationVersion, @"version": NSAboutPanelOptionVersion, @"copyright": @"Copyright" };
            for (NSString *key in keys) if (args[key]) options[keys[key]] = args[key];
            if (args[@"credits"]) options[NSAboutPanelOptionCredits] = [[NSAttributedString alloc] initWithString:args[@"credits"]];
            if (args[@"iconPath"]) {
                NSImage *image = [[NSImage alloc] initWithContentsOfFile:args[@"iconPath"]];
                if (!image) return strdup("{\"error\":\"Cannot load the icon image\"}");
                options[NSAboutPanelOptionApplicationIcon] = image;
            }
            OmappAboutOptions = options;
        }
    } else if ([op isEqualToString:@"app.loginItem"]) {
        if (@available(macOS 13, *)) {
            SMAppService *service = SMAppService.mainAppService;
            if (args != [NSNull null] && [args boolValue] != (service.status == SMAppServiceStatusEnabled)) {
                if ([args boolValue]) [service registerAndReturnError:nil]; else [service unregisterAndReturnError:nil];
            }
            result = @{ @"openAtLogin": @((BOOL)(service.status == SMAppServiceStatusEnabled)), @"status": @[@"not-registered", @"enabled", @"requires-approval", @"not-found"][MIN(3, service.status)] };
        } else result = @{ @"openAtLogin": @NO, @"status": @"not-found" };
    }
    else if ([op hasPrefix:@"dialog."]) {
        NSNumber *request = args[@"async"];
        void (^emit)(NSDictionary *) = ^(NSDictionary *value) { OmappNativeEmit(@{ @"type": @"reply", @"id": request, @"value": value }); };
        if ([op isEqualToString:@"dialog.open"] || [op isEqualToString:@"dialog.save"]) {
            BOOL open = [op isEqualToString:@"dialog.open"];
            NSSavePanel *panel = open ? [NSOpenPanel openPanel] : [NSSavePanel savePanel];
            panel.title = args[@"title"] ?: (open ? @"Open" : @"Save");
            if (args[@"buttonLabel"]) panel.prompt = args[@"buttonLabel"];
            if (args[@"message"]) panel.message = args[@"message"];
            if (args[@"nameFieldLabel"] && !open) panel.nameFieldLabel = args[@"nameFieldLabel"];
            NSMutableArray *types = [NSMutableArray new];
            BOOL any = NO;
            for (NSDictionary *filter in args[@"filters"] ?: @[]) for (NSString *extension in filter[@"extensions"]) {
                if ([extension isEqual:@"*"]) any = YES;
                else if (@available(macOS 11.0, *)) { UTType *type = [UTType typeWithFilenameExtension:extension]; if (type) [types addObject:type]; }
            }
            if (@available(macOS 11.0, *)) if (types.count && !any) panel.allowedContentTypes = types;
            if (open) {
                NSOpenPanel *chooser = (NSOpenPanel *)panel;
                NSArray *properties = args[@"properties"] ?: @[@"openFile"];
                chooser.canChooseDirectories = [properties containsObject:@"openDirectory"];
                chooser.canChooseFiles = [properties containsObject:@"openFile"] || !chooser.canChooseDirectories;
                chooser.allowsMultipleSelection = [properties containsObject:@"multiSelections"];
                chooser.canCreateDirectories = [properties containsObject:@"createDirectory"];
                if (args[@"defaultPath"]) chooser.directoryURL = [NSURL fileURLWithPath:args[@"defaultPath"]];
            } else if (args[@"defaultPath"]) {
                NSString *path = args[@"defaultPath"];
                panel.directoryURL = [NSURL fileURLWithPath:path.stringByDeletingLastPathComponent];
                panel.nameFieldStringValue = path.lastPathComponent;
            }
            NSDictionary *(^finish)(NSModalResponse) = ^NSDictionary *(NSModalResponse response) {
                BOOL ok = response == NSModalResponseOK;
                if (!open) return @{ @"canceled": @(!ok), @"filePath": ok ? panel.URL.path : [NSNull null] };
                NSMutableArray *paths = [NSMutableArray new];
                if (ok) for (NSURL *url in ((NSOpenPanel *)panel).URLs) [paths addObject:url.path];
                return @{ @"canceled": @(!ok), @"filePaths": paths };
            };
            if (request) [panel beginWithCompletionHandler:^(NSModalResponse response) { emit(finish(response)); }];
            else result = finish([panel runModal]);
        } else if ([op isEqualToString:@"dialog.message"]) {
            NSAlert *alert = [NSAlert new];
            alert.messageText = args[@"message"] ?: @"";
            alert.informativeText = args[@"detail"] ?: @"";
            alert.alertStyle = [args[@"type"] isEqual:@"warning"] || [args[@"type"] isEqual:@"error"] ? NSAlertStyleCritical : NSAlertStyleInformational;
            NSArray *buttons = [args[@"buttons"] count] ? args[@"buttons"] : @[@"OK"];
            NSInteger defaultId = args[@"defaultId"] ? [args[@"defaultId"] integerValue] : 0, cancelId = args[@"cancelId"] ? [args[@"cancelId"] integerValue] : -1;
            for (NSUInteger i = 0; i < buttons.count; i++) {
                NSButton *button = [alert addButtonWithTitle:buttons[i]];
                button.keyEquivalent = (NSInteger)i == defaultId ? @"\r" : (NSInteger)i == cancelId ? @"\033" : @"";
            }
            if (args[@"checkboxLabel"]) {
                alert.showsSuppressionButton = YES;
                alert.suppressionButton.title = args[@"checkboxLabel"];
                alert.suppressionButton.state = [args[@"checkboxChecked"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
            }
            NSTextField *input = nil;
            if (args[@"input"]) {
                input = [[NSTextField alloc] initWithFrame:NSMakeRect(0, 0, 228, 22)];
                input.stringValue = args[@"input"];
                alert.accessoryView = input;
                alert.window.initialFirstResponder = input;
            }
            NSDictionary *(^finish)(NSModalResponse) = ^NSDictionary *(NSModalResponse response) {
                return @{ @"response": @(response - NSAlertFirstButtonReturn), @"checkboxChecked": @(alert.suppressionButton.state == NSControlStateValueOn), @"input": input.stringValue ?: @"" };
            };
            // As in Electron, the box is a sheet of the given window.
            NSNumber *handle = args[@"window"];
            NSWindow *parent = handle ? ((__bridge NSView *)(void *)(uintptr_t)handle.unsignedLongLongValue).window : nil;
            NSWindow *window = parent ?: NSApp.keyWindow ?: NSApp.mainWindow ?: NSApp.orderedWindows.firstObject, *host = nil;
            if (request && !window) {
                // An alert without a window has no non-modal form, so it hangs from a clear window.
                NSRect screen = NSScreen.mainScreen.visibleFrame;
                host = [[NSWindow alloc] initWithContentRect:NSMakeRect(NSMidX(screen) - 210, NSMidY(screen) + 120, 420, 1) styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
                host.opaque = NO;
                host.backgroundColor = NSColor.clearColor;
                host.releasedWhenClosed = NO;
                host.level = NSModalPanelWindowLevel;
                [host orderFrontRegardless];
                window = host;
            }
            if (request) [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) { emit(finish(response)); [host orderOut:nil]; }];
            else if (parent.visible && !parent.attachedSheet) {
                __block NSModalResponse response = NSModalResponseCancel;
                [alert beginSheetModalForWindow:parent completionHandler:^(NSModalResponse code) { response = code; [NSApp stopModal]; }];
                [NSApp runModalForWindow:parent];
                result = finish(response);
            } else result = finish([alert runModal]);
        } else return strdup("{\"error\":\"Unknown native operation\"}");
    } else return strdup("{\"error\":\"Unknown native operation\"}");
    return strdup(OmappJSON(@{ @"value": result }).UTF8String);
}

// The microphone access of the app, as an AVAuthorizationStatus: 0 before the user answered, 3 when they granted it.
// With `ask`, it asks the user first and waits for the answer. It gives -1 and does not ask for a bundled app without
// a usage description, because macOS kills an app that asks without it.
int omapp_microphone_access(bool ask) {
    dlopen("/System/Library/Frameworks/AVFoundation.framework/AVFoundation", RTLD_LAZY);
    Class device = NSClassFromString(@"AVCaptureDevice");
    __block int status = (int)[device authorizationStatusForMediaType:@"soun"];
    if (status != 0 || !ask) return status;
    NSBundle *bundle = NSBundle.mainBundle;
    if ([bundle.bundlePath.pathExtension isEqual:@"app"] && !bundle.infoDictionary[@"NSMicrophoneUsageDescription"]) return -1;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    [device requestAccessForMediaType:@"soun" completionHandler:^(BOOL granted) { status = granted ? 3 : 2; dispatch_semaphore_signal(done); }];
    dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
    return status;
}

char *omapp_date_patterns(void) {
    @autoreleasepool {
        NSLocale *locale = NSLocale.currentLocale;
        NSDateFormatter *formatter = [NSDateFormatter new];
        formatter.locale = locale;
        NSMutableArray *lines = [NSMutableArray array];
        for (NSString *template in @[ @"yyyyMMdd", @"jjmm", @"MMMMyyyy" ])
            [lines addObject:[NSDateFormatter dateFormatFromTemplate:template options:0 locale:locale] ?: template];
        [lines addObject:formatter.AMSymbol ?: @"AM"];
        [lines addObject:formatter.PMSymbol ?: @"PM"];
        [lines addObjectsFromArray:formatter.standaloneMonthSymbols ?: @[]];
        return strdup([lines componentsJoinedByString:@"\n"].UTF8String);
    }
}

// The HTTPS and HTTP proxies of the system settings and the hosts that skip them, as lines of a name and a value.
char *omapp_system_proxies(void) {
    @autoreleasepool {
        NSDictionary *settings = CFBridgingRelease(SCDynamicStoreCopyProxies(NULL));
        NSMutableArray *lines = [NSMutableArray array];
        for (NSArray *kind in @[ @[ @"https", @"HTTPS" ], @[ @"http", @"HTTP" ] ]) {
            NSString *host = settings[[kind[1] stringByAppendingString:@"Proxy"]];
            NSNumber *port = settings[[kind[1] stringByAppendingString:@"Port"]];
            if ([settings[[kind[1] stringByAppendingString:@"Enable"]] boolValue] && host.length)
                [lines addObject:[NSString stringWithFormat:@"%@ %@:%d", kind[0], host, port.intValue ?: 80]];
        }
        NSArray *exceptions = settings[(__bridge NSString *)kSCPropNetProxiesExceptionsList];
        if (exceptions.count) [lines addObject:[@"no " stringByAppendingString:[exceptions componentsJoinedByString:@","]]];
        return strdup([lines componentsJoinedByString:@"\n"].UTF8String);
    }
}

void omapp_native_free(char *text) { free(text); }
