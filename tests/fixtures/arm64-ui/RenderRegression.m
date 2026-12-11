#import "ui.h"

@interface RenderRegression : NSObject {
    UILabel *_coveredLabel;
    UIButton *_zeroWidthButton;
    UILabel *_visibleLabel;
    UIButton *_visibleTextControl;
}
- (void)open;
- (void)fillClippedText;
- (void)changeVisibleText:(UIButton *)sender;
@end

static CGRect box(CGFloat x, CGFloat y, CGFloat width, CGFloat height) {
    return (CGRect){{x, y}, {width, height}};
}

static UIButton *button(UIView *parent, CGRect frame) {
    UIButton *view = [UIButton buttonWithType:UIButtonTypeSystem];
    [view setFrame:frame];
    [parent addSubview:view];
    return view;
}

@implementation RenderRegression

- (void)open {
    CGRect bounds = [[UIScreen mainScreen] bounds];
    UIWindow *window = [[UIWindow alloc] initWithFrame:bounds];
    UIColor *white = [UIColor colorWithRed:1 green:1 blue:1 alpha:1];
    [window setBackgroundColor:white];

    CGRect narrow = box(32, 26, 8, 10);
    _coveredLabel = [[UILabel alloc] initWithFrame:narrow];
    [window addSubview:_coveredLabel];
    // Cover the label's entire frame so only leaked glyph pixels can change.
    UIView *cover = [[UIView alloc] initWithFrame:narrow];
    [cover setBackgroundColor:white];
    [window addSubview:cover];
    _zeroWidthButton = button(window, box(110, 36, 0, 18));

    _visibleLabel = [[UILabel alloc] initWithFrame:box(20, 54, 120, 22)];
    [_visibleLabel setText:@"Before"];
    [window addSubview:_visibleLabel];

    UIButton *clippingControl = button(window, box(16, 80, 48, 24));
    [clippingControl addTarget:self action:@selector(fillClippedText)
              forControlEvents:UIControlEventTouchUpInside];
    _visibleTextControl = button(window, box(96, 80, 48, 24));
    [_visibleTextControl addTarget:self action:@selector(changeVisibleText:)
                  forControlEvents:UIControlEventTouchUpInside];
    [window makeKeyAndVisible];
}

- (void)fillClippedText {
    [_coveredLabel setText:@"WWWW"];
    [_zeroWidthButton setTitle:@"WWWW" forState:UIControlStateNormal];
}

- (void)changeVisibleText:(UIButton *)sender {
    if (sender == _visibleTextControl) [_visibleLabel setText:@"After"];
}

@end

int main(void) {
    [[[RenderRegression alloc] init] open];
    return 0;
}
