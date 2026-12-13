# SPDX-License-Identifier: (GPL-2.0-only OR MIT)
KDIR ?= /lib/modules/$(shell uname -r)/build
RUSTC ?= /usr/bin/rustc
.PHONY: all clean
all: check-rustc
.PHONY: check-rustc
check-rustc:
	@expected=$$(sed -n 's/^CONFIG_RUSTC_VERSION_TEXT="\(.*\)"$$/\1/p' $(KDIR)/.config); \
	actual=$$($(RUSTC) --version); \
	if [ -n "$$expected" ] && [ "$$actual" != "$$expected" ]; then \
		echo "Kernel $(KDIR) expects $$expected, found $$actual" >&2; \
	fi
all clean:
	$(MAKE) -C $(KDIR) M=$(CURDIR) RUSTC=$(RUSTC) $(if $(filter clean,$@),clean,modules)
