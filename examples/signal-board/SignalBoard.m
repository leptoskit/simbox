#import "ui.h"

@interface SignalBoard : NSObject {
    NSUInteger _active;
    UIView *_lamp;
    UILabel *_status;
}
- (void)open;
- (void)toggleSignal:(UIButton *)sender;
- (NSUInteger)active;
@end

static SignalBoard *board;

static CGRect box(CGFloat x, CGFloat y, CGFloat width, CGFloat height) {
    return (CGRect){{x, y}, {width, height}};
}

static UIColor *rgb(unsigned color) {
    return [UIColor colorWithRed:((color >> 16) & 255) / 255.0
                          green:((color >> 8) & 255) / 255.0
                           blue:(color & 255) / 255.0 alpha:1];
}

static UIView *region(UIView *parent, CGRect frame, unsigned color) {
    UIView *view = [[UIView alloc] initWithFrame:frame];
    [view setBackgroundColor:rgb(color)];
    [parent addSubview:view];
    return view;
}

static UILabel *label(UIView *parent, CGRect frame, NSString *text,
                      CGFloat size, CGFloat weight, unsigned color) {
    UILabel *view = [[UILabel alloc] initWithFrame:frame];
    [view setText:text];
    [view setFont:[UIFont systemFontOfSize:size weight:weight]];
    [view setTextColor:rgb(color)];
    [parent addSubview:view];
    return view;
}

@implementation SignalBoard

- (void)open {
    UIScreen *screen = [UIScreen mainScreen];
    CGRect bounds = [screen bounds];
    CGFloat scale = [screen scale];
    CGFloat width = bounds.size.width;
    CGFloat height = bounds.size.height;
    CGFloat margin = width >= 600 ? 64 : 24;
    CGFloat panelWidth = width - 2 * margin;
    CGFloat panelHeight = height * 0.40;
    CGFloat pad = width >= 600 ? 40 : 24;
    CGFloat buttonWidth = (panelWidth - 2 * pad) * (width >= 600 ? 0.59 : 1.0);
    CGFloat buttonHeight = height * 0.065;
    if (buttonHeight > 68) buttonHeight = 68;
    CGFloat hairline = 1.0 / scale;

    UIWindow *window = [[UIWindow alloc] initWithFrame:bounds];
    [window setBackgroundColor:rgb(0x10191c)];
    UIView *root = region(window, bounds, 0x10191c);
    region(root, box(margin, height * 0.13, panelWidth, hairline), 0x46635b);
    label(root, box(margin, height * 0.13 + 12, panelWidth, 24),
          @"FIELD STATION", 13, 0.55, 0xa5c9b5);

    UIView *panel = region(root, box(margin, height * 0.27, panelWidth, panelHeight), 0x203333);
    region(panel, box(0, 0, panelWidth, 2), 0x85ae93);
    label(panel, box(pad, panelHeight * 0.10, panelWidth - 2 * pad, 56),
          @"Relay", width >= 600 ? 52 : 42, 0.72, 0xf2f3d9);
    label(panel, box(pad, panelHeight * 0.29, panelWidth - 2 * pad, 26),
          @"Signal transmitter", 17, 0, 0xadc3b6);

    _lamp = region(panel, box(pad, panelHeight * 0.515, 12, 12), 0x9ba9a2);
    _status = label(panel, box(pad + 24, panelHeight * 0.48, panelWidth - 2 * pad - 24, 34),
                    @"Standing by", 20, 0.60, 0xd0d9c6);

    UIButton *button = [UIButton buttonWithType:UIButtonTypeSystem];
    [button setFrame:box(pad, panelHeight * 0.71, buttonWidth, buttonHeight)];
    [[button titleLabel] setFont:[UIFont systemFontOfSize:17 weight:0.65]];
    [[button titleLabel] setTextAlignment:NSTextAlignmentCenter];
    [button setTitle:@"Send signal" forState:UIControlStateNormal];
    [button setTitleColor:rgb(0x18251e) forState:UIControlStateNormal];
    [button setBackgroundColor:rgb(0xd5e990)];
    [button addTarget:self action:@selector(toggleSignal:) forControlEvents:UIControlEventTouchUpInside];
    [panel addSubview:button];

    region(root, box(margin, height * 0.86, panelWidth, hairline), 0x46635b);
    [window makeKeyAndVisible];
}

- (void)toggleSignal:(UIButton *)sender {
    _active ^= 1;
    [_status setText:_active ? @"Signal live" : @"Standing by"];
    [_lamp setBackgroundColor:rgb(_active ? 0xf6d377 : 0x9ba9a2)];
    [sender setTitle:_active ? @"Stop signal" : @"Send signal" forState:UIControlStateNormal];
    [sender setBackgroundColor:rgb(_active ? 0xf6d377 : 0xd5e990)];
}

- (NSUInteger)active {
    return _active;
}

@end

NSUInteger ProbeState(void) {
    return [board active];
}

int main(void) {
    board = [[SignalBoard alloc] init];
    [board open];
    return 0;
}
