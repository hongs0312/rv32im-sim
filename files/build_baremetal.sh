#!/bin/bash
set -euo pipefail

echo "컴파일 중: main.c + common.c (Baremetal)"

# 1. ELF 파일 생성
riscv64-unknown-elf-gcc -O2 -ffreestanding -nostdlib -mabi=ilp32 -march=rv32im -mno-relax \
    -T linker.ld entry.s main.c common.c -o temp.elf

# 2. BIN 파일 추출
riscv64-unknown-elf-objcopy -O binary temp.elf baremetal.bin

echo "빌드 완료: baremetal.bin"