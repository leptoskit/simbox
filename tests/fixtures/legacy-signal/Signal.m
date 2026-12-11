// SPDX-License-Identifier: MIT
// Self-contained ARMv7 UIKit fixture, without SDK headers or startup objects.
typedef struct { float x, y; } Point;
typedef struct { float width, height; } Size;
typedef struct { Point origin; Size size; } Rect;

__attribute__((objc_root_class))
@interface NSObject
+ (id)alloc;
@end
@interface NSString : NSObject
+ (id)stringWithUTF8String:(const char *)value;
@end
@interface UIScreen : NSObject
+ (UIScreen *)mainScreen;
- (Rect)bounds;
@end
@interface UIColor : NSObject
+ (id)blueColor;
+ (id)greenColor;
@end
@interface UIView : NSObject
- (id)initWithFrame:(Rect)rect;
- (void)setFrame:(Rect)rect;
- (void)setBackgroundColor:(UIColor *)color;
- (void)addSubview:(UIView *)view;
@end
@interface UIWindow : UIView
- (void)makeKeyAndVisible;
@end
@interface UIButton : UIView
+ (id)buttonWithType:(unsigned)type;
- (void)setTitle:(NSString *)title forState:(unsigned)state;
- (void)addTarget:(id)obj action:(SEL)selector forControlEvents:(unsigned)mask;
@end
extern int UIApplicationMain(int, char **, id, id);

@interface SignalDelegate : NSObject
- (void)applicationDidFinishLaunching:(id)application;
- (void)toggleSignal;
@end
static UIWindow *window;
static UIButton *button;
static unsigned enabled;
@implementation SignalDelegate
- (void)applicationDidFinishLaunching:(id)application {
  // Keep a fixed portrait layout so landscape captures show the display rotation.
  window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
  [window setBackgroundColor:[UIColor blueColor]];
  button = [UIButton buttonWithType:1];
  [button setFrame:(Rect){{60, 200}, {200, 64}}];
  [button setTitle:[NSString stringWithUTF8String:"Turn signal on"] forState:0];
  [button addTarget:self action:@selector(toggleSignal) forControlEvents:1u << 6];
  [window addSubview:button];
  [window makeKeyAndVisible];
}
- (void)toggleSignal {
  enabled ^= 1;
  [window setBackgroundColor:enabled ? [UIColor greenColor] : [UIColor blueColor]];
  [button setTitle:[NSString stringWithUTF8String:enabled ? "Turn signal off" : "Turn signal on"] forState:0];
}
@end
int main(void) {
  char *argv[] = { "Signal", (void *)0 };
  return UIApplicationMain(1, argv, (id)0, [NSString stringWithUTF8String:"SignalDelegate"]);
}
