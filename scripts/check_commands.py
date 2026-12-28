# -*- coding: utf-8 -*-
# 发版前自检：所有 #[tauri::command] 函数必须出现在 lib.rs 的 generate_handler! 注册表中
# v1.5.13 起命令分散在 commands/*.rs 与 platform.rs，需全目录扫描；
# 历史教训：命令未注册 = 运行时 IPC 静默失败，cargo 不报错（见记忆 root-cause-before-bandaid）
import io, os, re, sys

ROOT = os.path.join('src-tauri', 'src')
defined = {}
for dirpath, _dirnames, filenames in os.walk(ROOT):
    for fname in filenames:
        if not fname.endswith('.rs'):
            continue
        path = os.path.join(dirpath, fname)
        src = io.open(path, encoding='utf-8').read().replace('\r\n', '\n')
        for m in re.finditer(r'#\[tauri::command\]\s*(?:pub(?:\([^)]*\))? )?(?:async )?fn\s+(\w+)', src):
            defined[m.group(1)] = path

lib = io.open(os.path.join(ROOT, 'lib.rs'), encoding='utf-8').read().replace('\r\n', '\n')
m = re.search(r'generate_handler!\[(.*?)\]\)', lib, re.S)
if not m:
    print('FAIL: 找不到 generate_handler'); sys.exit(1)
registered = set()
for line in m.group(1).splitlines():
    mm = re.match(r'\s*[\w:]*?(\w+),\s*$', line)
    if mm:
        registered.add(mm.group(1))

missing = set(defined) - registered
extra = registered - set(defined)
if missing:
    print('FAIL: 未注册的命令:', sorted(missing)); sys.exit(1)
if extra:
    print('FAIL: 注册了但未定义:', sorted(extra)); sys.exit(1)
print('OK: %d 个命令全部注册' % len(defined))
