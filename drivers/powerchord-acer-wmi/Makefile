obj-m += powerchord_acer_wmi.o

KDIR ?= /lib/modules/$(shell uname -r)/build
PWD := $(shell pwd)

# CachyOS kernels are built with Clang/LLVM; auto-enable LLVM=1 when CONFIG_CC_IS_CLANG=y.
LLVM_FLAG := $(if $(shell grep -q '^CONFIG_CC_IS_CLANG=y' $(KDIR)/.config 2>/dev/null && echo 1),LLVM=1,)

all:
	$(MAKE) $(LLVM_FLAG) -C $(KDIR) M=$(PWD) modules

clean:
	$(MAKE) $(LLVM_FLAG) -C $(KDIR) M=$(PWD) clean
