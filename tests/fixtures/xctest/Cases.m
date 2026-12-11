// Independent, narrow declarations for the calls emitted by this fixture.
@class NSString;
__attribute__((objc_root_class)) @interface XCTestCase
- (void)recordFailureWithDescription:(NSString *)description
                              inFile:(NSString *)file
                              atLine:(unsigned long)line
                            expected:(_Bool)expected;
@end

#ifndef SAMPLE
#define SAMPLE 7
#endif
#ifndef CASE_CLASS
#define CASE_CLASS GaugeTests
#endif
#ifndef CASE_METHOD
#define CASE_METHOD testReading
#endif
static volatile int reading = SAMPLE;

@interface CASE_CLASS : XCTestCase
@end

#if defined(EXTRA_MESSAGE)
@interface XCTestCase (FixtureOnly)
- (void)unavailableOperation;
@end
#endif

@implementation CASE_CLASS
- (void)CASE_METHOD {
    if ((reading * 3 + 1) != 22) {
        [self recordFailureWithDescription:@"reading out of range"
                                    inFile:@"Cases.m"
                                    atLine:__LINE__
                                  expected:1];
    }
}

- (void)testControl {
    if (reading < 0) {
        [self recordFailureWithDescription:@"negative reading"
                                    inFile:@"Cases.m"
                                    atLine:__LINE__
                                  expected:1];
    }
#if defined(EXTRA_MESSAGE)
    [self unavailableOperation];
#elif defined(SPIN)
    while (reading) {}
#endif
}

#if defined(SETUP)
- (void)setUp {}
#endif

#if defined(REGISTER_SAMPLE)
- (void)testRegisterCompare {
    static volatile int left = -7;
    static volatile int right = REGISTER_SAMPLE;
    if (left != right) {
        [self recordFailureWithDescription:@"word registers differ"
                                    inFile:@"Cases.m"
                                    atLine:__LINE__
                                  expected:1];
    }
}

- (void)testWideImmediateCompare {
    static volatile unsigned long reading = WIDE_SAMPLE;
    if (reading != 7UL) {
        [self recordFailureWithDescription:@"wide register differs from immediate"
                                    inFile:@"Cases.m"
                                    atLine:__LINE__
                                  expected:1];
    }
}

- (void)testWideRegisterCompare {
    static volatile unsigned long left = 7UL;
    static volatile unsigned long right = WIDE_SAMPLE;
    if (left != right) {
        [self recordFailureWithDescription:@"wide registers differ"
                                    inFile:@"Cases.m"
                                    atLine:__LINE__
                                  expected:1];
    }
}

- (void)testCompareEncodings {
    // Exercise the largest shift at each width, then the zero and SP aliases.
    __asm__ volatile(
        "movz x8, #0x8000, lsl #48\n"
        "movz x9, #1\n"
        "sub x10, x9, #2\n"
        "cmp x8, x9, lsl #63\n"
        "b.ne 1f\n"
        "cmp x9, x8, lsr #63\n"
        "b.ne 1f\n"
        "cmp x10, x8, asr #63\n"
        "b.ne 1f\n"
        "movz x8, #0x8000, lsl #16\n"
        "cmp w8, w9, lsl #31\n"
        "b.ne 1f\n"
        "cmp w9, w10, lsr #31\n"
        "b.ne 1f\n"
        "cmp w10, w8, asr #31\n"
        "b.ne 1f\n"
        "movz x8, #1, lsl #32\n"
        "cmp w8, wzr\n"
        "b.ne 1f\n"
        "mov x11, sp\n"
        "add sp, x8, #1, lsl #12\n"
        "cmp wsp, #1, lsl #12\n"
        "b.ne 1f\n"
        "cmp sp, #1, lsl #12\n"
        "b.eq 1f\n"
        "cmp sp, #0\n"
        "b.eq 1f\n"
        "mov sp, x11\n"
        "cmp xzr, x8, lsr #63\n"
        "b.eq 2f\n"
        "1: brk #0\n"
        "2:\n"
        ::: "x8", "x9", "x10", "x11", "cc");
}
#endif
@end
