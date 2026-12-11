# Build only when explicitly requested, independently of Cargo.
OUTPUT ?= simbox-arm64-ui
CFLAGS ?= -O2

.PHONY: all
all:
	pkg-config --exists 'unicorn >= 2.0' 'cairo >= 1.14'
	$(CC) -std=c11 -Wall -Wextra -Werror $(CPPFLAGS) $(CFLAGS) \
		$(shell pkg-config --cflags unicorn cairo) host.c macho.c $(LDFLAGS) \
		$(shell pkg-config --libs unicorn cairo) -lm -o "$(OUTPUT)"
