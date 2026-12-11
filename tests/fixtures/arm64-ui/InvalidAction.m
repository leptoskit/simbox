#import "ui.h"

@interface InvalidAction : NSObject
- (void)eventAction:(UIButton *)sender forEvent:(id)event;
@end

@implementation InvalidAction
- (void)eventAction:(UIButton *)sender forEvent:(id)event {
    (void)sender;
    (void)event;
}
@end

int main(void) {
    CGRect bounds = [[UIScreen mainScreen] bounds];
    UIWindow *window = [[UIWindow alloc] initWithFrame:bounds];
    UIButton *button = [UIButton buttonWithType:UIButtonTypeSystem];
    [button setFrame:bounds];
    [window addSubview:button];
    [button addTarget:[[InvalidAction alloc] init] action:@selector(eventAction:forEvent:)
     forControlEvents:UIControlEventTouchUpInside];
    [window makeKeyAndVisible];
    return 0;
}
