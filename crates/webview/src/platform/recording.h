#import <AVFoundation/AVFoundation.h>

// WebKit supplies the view's own pixels. AVFoundation gets at most one frame in flight.
@interface OmappRecording : NSObject
@property(nonatomic, strong) AVAssetWriter *writer;
@property(nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor *pixels;
@property(nonatomic, strong) NSTimer *timer;
@property(nonatomic, weak) WKWebView *view;
@property(nonatomic, strong) NSBitmapImageRep *overlay;
@property(nonatomic, copy) void (^started)(NSString *);
@property(nonatomic) NSTimeInterval start;
@property(nonatomic) BOOL busy;
@end

@implementation OmappRecording
- (void)invalidate {
    [_timer invalidate];
    _timer = nil;
    if (_writer.status == AVAssetWriterStatusWriting) [_writer cancelWriting];
}

- (void)capture {
    if (_busy || !_view || !_pixels.assetWriterInput.readyForMoreMediaData) return;
    _busy = YES;
    NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
    WKSnapshotConfiguration *config = [WKSnapshotConfiguration new];
    config.afterScreenUpdates = NO;
    [_view takeSnapshotWithConfiguration:config completionHandler:^(NSImage *image, NSError *error) {
        if (!self.timer) return;
        CGImageRef frame = [image CGImageForProposedRect:NULL context:nil hints:nil];
        if (!frame) {
            self.busy = NO;
            if (self.started) self.started(error.localizedDescription ?: @"Cannot capture the web view");
            return;
        }
        CGImageRetain(frame);
        CGImageRef overlay = CGImageRetain(self.overlay.CGImage);
        AVAssetWriterInputPixelBufferAdaptor *pixels = self.pixels;
        CVPixelBufferPoolRef pool = CVPixelBufferPoolRetain(pixels.pixelBufferPool);
        if (!self.start) self.start = now;
        CMTime time = CMTimeMakeWithSeconds(now - self.start, 60000);
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            CVPixelBufferRef buffer = NULL;
            if (pool && CVPixelBufferPoolCreatePixelBuffer(NULL, pool, &buffer) == kCVReturnSuccess) {
                CVPixelBufferLockBaseAddress(buffer, 0);
                size_t w = CVPixelBufferGetWidth(buffer), h = CVPixelBufferGetHeight(buffer);
                CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
                CGContextRef ctx = CGBitmapContextCreate(CVPixelBufferGetBaseAddress(buffer), w, h, 8,
                    CVPixelBufferGetBytesPerRow(buffer), rgb, kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
                CGColorSpaceRelease(rgb);
                if (ctx) {
                    double width = CGImageGetWidth(frame), height = CGImageGetHeight(frame);
                    double scale = MIN(w / width, h / height);
                    CGContextSetRGBFillColor(ctx, 0, 0, 0, 1);
                    CGContextFillRect(ctx, CGRectMake(0, 0, w, h));
                    CGRect content = CGRectMake((w - width * scale) / 2, (h - height * scale) / 2, width * scale, height * scale);
                    CGContextDrawImage(ctx, content, frame);
                    if (overlay) CGContextDrawImage(ctx, content, overlay);
                    CGContextRelease(ctx);
                }
                CVPixelBufferUnlockBaseAddress(buffer, 0);
                if (!ctx) { CVPixelBufferRelease(buffer); buffer = NULL; }
            }
            CVPixelBufferPoolRelease(pool);
            CGImageRelease(frame);
            CGImageRelease(overlay);
            dispatch_async(dispatch_get_main_queue(), ^{
                self.busy = NO;
                if (self.timer) {
                    BOOL written = buffer && pixels.assetWriterInput.readyForMoreMediaData && [pixels appendPixelBuffer:buffer withPresentationTime:time];
                    if (self.started) self.started(written ? nil : self.writer.error.localizedDescription ?: @"Could not write the first frame");
                    else if (self.writer.status == AVAssetWriterStatusFailed) [self invalidate];
                }
                if (buffer) CVPixelBufferRelease(buffer);
            });
        });
    }];
}

- (NSString *)begin:(WKWebView *)view path:(NSString *)path rate:(NSInteger)rate {
    _view = view;
    CGSize size = view.bounds.size;
    if (size.width < 1 || size.height < 1) return @"The web view has no size";
    CGFloat scale = MIN(view.window.backingScaleFactor ?: 1, 3840.0 / MAX(size.width, size.height));
    NSNumber *w = @(2 * MAX(1, round(size.width * scale / 2)));
    NSNumber *h = @(2 * MAX(1, round(size.height * scale / 2)));
    NSError *error = nil;
    _writer = [[AVAssetWriter alloc] initWithURL:[NSURL fileURLWithPath:path] fileType:AVFileTypeMPEG4 error:&error];
    if (!_writer) return error.localizedDescription ?: @"Could not create MPEG-4 file";
    AVAssetWriterInput *input = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:@{
        AVVideoCodecKey:AVVideoCodecTypeH264, AVVideoWidthKey:w, AVVideoHeightKey:h,
        AVVideoCompressionPropertiesKey:@{AVVideoExpectedSourceFrameRateKey:@(rate), AVVideoAllowFrameReorderingKey:@NO}
    }];
    input.expectsMediaDataInRealTime = YES;
    _pixels = [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:input sourcePixelBufferAttributes:@{
        (id)kCVPixelBufferWidthKey:w, (id)kCVPixelBufferHeightKey:h, (id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA),
        (id)kCVPixelBufferCGImageCompatibilityKey:@YES, (id)kCVPixelBufferCGBitmapContextCompatibilityKey:@YES
    }];
    if (![_writer canAddInput:input]) return @"Cannot encode video at this size";
    [_writer addInput:input];
    if (![_writer startWriting]) return _writer.error.localizedDescription ?: @"Could not start video recording";
    [_writer startSessionAtSourceTime:kCMTimeZero];
    __weak OmappRecording *weak = self;
    _timer = [NSTimer timerWithTimeInterval:1.0 / rate repeats:YES block:^(__unused NSTimer *timer) { [weak capture]; }];
    [NSRunLoop.mainRunLoop addTimer:_timer forMode:NSRunLoopCommonModes];
    [self capture];
    return nil;
}
@end
