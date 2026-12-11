// SPDX-License-Identifier: Unlicense
#ifndef SIMBOX_XCTEST_H
#define SIMBOX_XCTEST_H

#if !defined(__OBJC__) || defined(__cplusplus) || !defined(__clang__)
#error "This XCTest subset requires Clang Objective-C (.m)"
#endif

@class NSString;

__attribute__((objc_root_class))
@interface XCTestCase
- (void)recordFailureWithDescription:(NSString *)description
                              inFile:(NSString *)file
                              atLine:(unsigned long)line
                            expected:(_Bool)expected;
@end

// The generic selection checks the type without evaluating the operand.
#define SIMBOX_XCTEST_CHECK_INTEGER(value)                                     \
    _Static_assert(_Generic((value),                                           \
        _Bool: 1, char: 1, signed char: 1, unsigned char: 1,                      \
        short: 1, unsigned short: 1, int: 1, unsigned int: 1,                    \
        long: 1, unsigned long: 1, long long: 1, unsigned long long: 1,          \
        default: 0), "XCTest assertion requires a standard integer operand")

// The one-argument macro rejects formatting arguments even for a passing test.
#define SIMBOX_XCTEST_ONE_DESCRIPTION(text) (text)
#define SIMBOX_XCTEST_FIRST(first, ...) first
#define SIMBOX_XCTEST_DESCRIPTION(fallback, ...)                                \
    SIMBOX_XCTEST_FIRST(                                                        \
        __VA_OPT__(SIMBOX_XCTEST_ONE_DESCRIPTION(__VA_ARGS__),) fallback)

#define SIMBOX_XCTEST_RECORD(description)                                      \
    _Static_assert(_Generic((description), NSString *: 1, default: 0) &&        \
                   __builtin_constant_p(!!(description)) && !!(description),   \
                   "XCTest assertion requires a constant Objective-C string"); \
    [self recordFailureWithDescription:(description)                            \
                                inFile:@__FILE__                                \
                                atLine:__LINE__                                 \
                              expected:1]

#define XCTAssertEqual(left, right, ...)                                       \
    do {                                                                        \
        SIMBOX_XCTEST_CHECK_INTEGER(left);                                      \
        SIMBOX_XCTEST_CHECK_INTEGER(right);                                     \
        if ((left) != (right)) {                                                \
            SIMBOX_XCTEST_RECORD(SIMBOX_XCTEST_DESCRIPTION(                       \
                @"XCTAssertEqual failed", __VA_ARGS__));                         \
        }                                                                       \
    } while (0)

#define XCTAssertTrue(value, ...)                                              \
    do {                                                                        \
        SIMBOX_XCTEST_CHECK_INTEGER(value);                                     \
        if (!(value)) {                                                         \
            SIMBOX_XCTEST_RECORD(SIMBOX_XCTEST_DESCRIPTION(                       \
                @"XCTAssertTrue failed", __VA_ARGS__));                          \
        }                                                                       \
    } while (0)

#define XCTAssertFalse(value, ...)                                             \
    do {                                                                        \
        SIMBOX_XCTEST_CHECK_INTEGER(value);                                     \
        if (value) {                                                            \
            SIMBOX_XCTEST_RECORD(SIMBOX_XCTEST_DESCRIPTION(                       \
                @"XCTAssertFalse failed", __VA_ARGS__));                         \
        }                                                                       \
    } while (0)

#endif
