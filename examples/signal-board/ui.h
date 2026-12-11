/* Original declarations of the public API slice used by this guest. */
typedef double CGFloat;
typedef unsigned long NSUInteger;
typedef long NSInteger;
typedef struct { CGFloat x, y; } CGPoint;
typedef struct { CGFloat width, height; } CGSize;
typedef struct { CGPoint origin; CGSize size; } CGRect;
typedef enum : NSInteger { NSTextAlignmentLeft = 0, NSTextAlignmentCenter = 1 } NSTextAlignment;
typedef enum : NSInteger { UIButtonTypeSystem = 1 } UIButtonType;
typedef enum : NSUInteger { UIControlStateNormal = 0 } UIControlState;
typedef enum : NSUInteger { UIControlEventTouchUpInside = 1UL << 6 } UIControlEvents;

__attribute__((objc_root_class))
@interface NSObject { Class isa; }
+ (instancetype)alloc;
- (instancetype)init;
@end

@class NSString;
@interface UIColor : NSObject
+ (UIColor *)colorWithRed:(CGFloat)red green:(CGFloat)green blue:(CGFloat)blue alpha:(CGFloat)alpha;
@end

@interface UIFont : NSObject
+ (UIFont *)systemFontOfSize:(CGFloat)size weight:(CGFloat)weight;
@end

@interface UIScreen : NSObject
+ (UIScreen *)mainScreen;
- (CGRect)bounds;
- (CGFloat)scale;
@end

@interface UIView : NSObject
- (instancetype)initWithFrame:(CGRect)frame;
- (void)setBackgroundColor:(UIColor *)color;
- (void)addSubview:(UIView *)view;
- (void)setFrame:(CGRect)frame;
@end

@interface UIWindow : UIView
- (void)makeKeyAndVisible;
@end

@interface UILabel : UIView
- (void)setText:(NSString *)text;
- (void)setTextColor:(UIColor *)color;
- (void)setFont:(UIFont *)font;
- (void)setTextAlignment:(NSTextAlignment)alignment;
@end

@interface UIControl : UIView
- (void)addTarget:(id)target action:(SEL)action forControlEvents:(UIControlEvents)events;
@end

@interface UIButton : UIControl
+ (instancetype)buttonWithType:(UIButtonType)type;
- (void)setTitle:(NSString *)title forState:(UIControlState)state;
- (void)setTitleColor:(UIColor *)color forState:(UIControlState)state;
- (UILabel *)titleLabel;
@end
