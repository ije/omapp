#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#include <stdio.h>
#include <stdlib.h>
void *omapp_browser_create(void *,const char *,const char *,void (*)(void *,const char *),void *);
void omapp_browser_destroy(void *);
void omapp_browser_attach(void *, void *);
void omapp_browser_bounds(void *, double, double, double, double);
char *omapp_browser_command(void *,const char *,const char *);
void omapp_browser_free(char *);
static void *browser;
static int done;
static void event(void *context,const char *message) {
    NSDictionary *value=[NSJSONSerialization JSONObjectWithData:[[NSString stringWithUTF8String:message] dataUsingEncoding:NSUTF8StringEncoding] options:0 error:nil];
    if ([value[@"type"] isEqual:@"did-finish-load"]) {
        omapp_browser_free(omapp_browser_command(browser,"evaluate","{\"id\":1,\"script\":\"Promise.resolve(document.getElementById('title').textContent + ':' + (6 * 7) + ':' + typeof process)\"}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==1) {
        if (![value[@"value"] isEqual:@"WebKit:42:undefined"]) { done=2; return; }
        printf("%s\n",message);
        omapp_browser_free(omapp_browser_command(browser,"cookies.set","{\"id\":2,\"details\":{\"url\":\"https://example.test/\",\"name\":\"omapp-test\",\"value\":\"hello\",\"secure\":true}}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==2) {
        if (value[@"error"]) { done=2; return; }
        omapp_browser_free(omapp_browser_command(browser,"cookies.get","{\"id\":3,\"filter\":{\"url\":\"https://example.test/\"}}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==3) {
        NSArray *cookies=value[@"value"];
        if (![cookies isKindOfClass:[NSArray class]] || cookies.count!=1 || ![cookies[0][@"value"] isEqual:@"hello"]) { done=2; return; }
        omapp_browser_free(omapp_browser_command(browser,"cookies.remove","{\"id\":4,\"filter\":{\"url\":\"https://example.test/\",\"name\":\"omapp-test\"}}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==4) {
        omapp_browser_free(omapp_browser_command(browser,"cookies.get","{\"id\":5,\"filter\":{}}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==5) {
        if (![value[@"value"] isKindOfClass:[NSArray class]] || [value[@"value"] count]!=0) { done=2; return; }
        omapp_browser_free(omapp_browser_command(browser,"evaluate","{\"id\":6,\"script\":\"'x'.repeat(4 * 1024 * 1024)\"}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==6) {
        if (![value[@"error"] isEqual:@"Browser result exceeds 4 MiB"]) { done=2; return; }
        // A guest message over the limit throws in the guest. One that goes around the check comes as an error.
        omapp_browser_free(omapp_browser_command(browser,"evaluate","{\"id\":8,\"script\":\"try { omapp.postMessage('x'.repeat(5 * 1024 * 1024)); 'sent' } catch (error) { error.message }\"}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==8) {
        if (![value[@"value"] isEqual:@"The message exceeds 4 MiB"]) { done=2; return; }
        omapp_browser_free(omapp_browser_command(browser,"evaluate","{\"id\":9,\"script\":\"window.webkit.messageHandlers.omapp.postMessage({ kind: 'message', data: 'x'.repeat(5 * 1024 * 1024) })\"}"));
    } else if ([value[@"type"] isEqual:@"message"]) {
        if (![value[@"data"][@"kind"] isEqual:@"error"] || ![value[@"data"][@"message"] hasPrefix:@"A message of the page exceeds 4 MiB"]) { done=2; return; }
        // A capture of a big view with noise is larger than 4 MiB.
        omapp_browser_bounds(browser,0,0,1600,1200);
        omapp_browser_free(omapp_browser_command(browser,"evaluate","{\"id\":10,\"script\":\"const c = document.body.appendChild(document.createElement('canvas')); c.width = 1600; c.height = 1200; c.style = 'position:fixed;inset:0'; const x = c.getContext('2d'), d = x.createImageData(1600, 1200); crypto.getRandomValues(d.data.subarray(0, 65536)); for (let i = 65536; i < d.data.length; i += 65536) d.data.copyWithin(i, 0, 65536); for (let i = 0; i < d.data.length; i += 4) d.data[i + 3] = 255, d.data[i] ^= i >> 7; x.putImageData(d, 0, 0); new Promise(r => setTimeout(r, 200))\"}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==10) {
        omapp_browser_free(omapp_browser_command(browser,"capture","{\"id\":11}"));
    } else if ([value[@"type"] isEqual:@"evaluation"] && [value[@"id"] intValue]==11) {
        NSString *png=value[@"value"][@"png"];
        if (png.length <= 4 * 1024 * 1024) fprintf(stderr,"capture: %s\n",[[value description] substringToIndex:MIN(300,[value description].length)].UTF8String);
        done=png.length > 4 * 1024 * 1024?1:2;
    } else if ([value[@"type"] isEqual:@"did-fail-load"]) done=2;
}
int main(int argc, const char *argv[]) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        __weak id owner;
        @autoreleasepool {
        // The first argument is the bridge script of the crate.
        NSString *bridge=argc>1?[NSString stringWithFormat:@"(%@)(data=>window.webkit.messageHandlers.omapp.postMessage(data))",[NSString stringWithContentsOfFile:@(argv[1]) encoding:NSUTF8StringEncoding error:nil]]:nil;
        browser=omapp_browser_create(NULL,"{\"show\":false,\"inspectable\":true}",bridge.UTF8String,event,NULL);
        if (!browser) return 3;
        owner=(__bridge id)browser;
        NSWindow *parent=[[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,1600,1200) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        parent.releasedWhenClosed=NO;
        omapp_browser_bounds(browser,10,20,300,200);
        omapp_browser_attach(browser,(__bridge void *)parent.contentView);
        NSRect frame=parent.contentView.subviews.lastObject.frame;
        if (frame.origin.x!=10 || frame.origin.y!=980 || frame.size.width!=300 || frame.size.height!=200) return 6;
        NSView *native=parent.contentView.subviews.lastObject;
        omapp_browser_free(omapp_browser_command(browser,"visible","false"));
        omapp_browser_bounds(browser,10,20,300,200);
        if (!native.hidden) return 7;
        omapp_browser_free(omapp_browser_command(browser,"visible","true"));
        if (native.hidden) return 8;
        omapp_browser_attach(browser,NULL);
        if (native.superview) return 9;
        omapp_browser_attach(browser,(__bridge void *)parent.contentView);
        if (native.superview!=parent.contentView || native.frame.origin.y!=980) return 10;
        [parent.contentView addSubview:[[NSView alloc] initWithFrame:NSZeroRect]];
        omapp_browser_attach(browser,(__bridge void *)parent.contentView);
        if (parent.contentView.subviews.lastObject!=native) return 11;
        omapp_browser_free(omapp_browser_command(browser,"loadHTML","{\"html\":\"<h1 id='title'>WebKit</h1>\",\"baseURL\":\"about:blank\"}"));
        NSDate *deadline=[NSDate dateWithTimeIntervalSinceNow:15];
        while (!done && [deadline timeIntervalSinceNow]>0) @autoreleasepool { [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]]; }
        omapp_browser_free(omapp_browser_command(browser,"evaluate","{\"id\":7,\"script\":\"new Promise(r=>window.keep=r)\"}"));
        omapp_browser_destroy(browser);
        [parent close];
        }
        for (int i=0; i<10 && owner; i++) @autoreleasepool { [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]]; }
        if (done!=1) return 4;
        if (owner) return 12;
        return 0;
    }
}
