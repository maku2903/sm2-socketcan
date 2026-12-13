# SPDX-License-Identifier: (GPL-2.0-only OR MIT)
KDIR ?= /lib/modules/$(shell uname -r)/build
.PHONY: all clean
all:
	+@compiler=$$(./compiler "$(KDIR)" "$(RUSTC)") && \
	$(MAKE) -C "$(KDIR)" M="$(CURDIR)" RUSTC="$$compiler" modules
clean:
	$(MAKE) -C "$(KDIR)" M="$(CURDIR)" clean
