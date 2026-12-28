// The least a Mac app can do: a window with something drawn in it.
#import <Cocoa/Cocoa.h>
#import <libproc.h>
#import <sys/time.h>
static void mark(const char *what) {
    struct proc_bsdinfo info; struct timeval now;
    proc_pidinfo(getpid(), PROC_PIDTBSDINFO, 0, &info, sizeof info);
    gettimeofday(&now, NULL);
    double age = (now.tv_sec - (double)info.pbi_start_tvsec) * 1000 + (now.tv_usec - (double)info.pbi_start_tvusec) / 1000;
    fprintf(stderr, "MARK %s %.1f\n", what, age);
}
@interface V : NSView @end
@implementation V
- (void)drawRect:(NSRect)r { [[NSColor blackColor] set]; NSRectFill(r); mark("painted"); exit(0); }
@end
@interface D : NSObject <NSApplicationDelegate> @property NSWindow *w; @end
@implementation D
- (void)applicationDidFinishLaunching:(NSNotification *)n {
    mark("launched");
    self.w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1000, 700) styleMask:15 backing:NSBackingStoreBuffered defer:NO];
    self.w.contentView = [V new];
    mark("window");
    [self.w makeKeyAndOrderFront:nil];
}
@end
int main(void) {
    mark("main");
    NSApplication *a = [NSApplication sharedApplication];
    [a setActivationPolicy:NSApplicationActivationPolicyRegular];
    D *d = [D new]; a.delegate = d; mark("application"); [a run];
}
