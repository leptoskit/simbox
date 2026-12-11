// SDK-free declarations for the narrow integer assertion ABI exercised here.
__attribute__((objc_root_class)) @interface NSObject { Class isa; }
@end
@interface XCTestCase : NSObject
@end
@interface NSValue : NSObject
+ (id)value:(const void *)address withObjCType:(const char *)encoding;
@end
@interface NSString : NSObject
+ (id)stringWithFormat:(id)format, ...;
@end
extern char *getenv(const char *);
extern int atoi(const char *);
extern id _XCTDescriptionForValue(id);
extern id _XCTFailureFormat(unsigned long, unsigned long);
extern void _XCTFailureHandler(id, _Bool, const char *, unsigned long, id, id);

@interface AltitudeTests : XCTestCase
@end
@implementation AltitudeTests
- (void)testSummit {
    const char *raw = getenv("SUMMIT=");
    int altitude = raw ? atoi(raw) : 17;
    int target = 17;
    if (altitude != target) {
        id sample = [NSValue value:&altitude withObjCType:@encode(int)];
        id goal = [NSValue value:&target withObjCType:@encode(int)];
        id detail = [NSString stringWithFormat:_XCTFailureFormat(5, 0),
                     @"altitude", @"target", _XCTDescriptionForValue(sample),
                     _XCTDescriptionForValue(goal)];
        _XCTFailureHandler((id)0, 1, __FILE__, __LINE__, detail, @"check elevation");
#ifdef SECOND_CLAIM
        extern void *claimAgain(void *) __asm__("_objc_retainAutoreleasedReturnValue");
        claimAgain((__bridge void *)sample);
#endif
    }
}
- (void)testHorizon {}
@end
