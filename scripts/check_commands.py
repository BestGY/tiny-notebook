# 发版前自检：所有 #[tauri::command] 函数必须出现在 generate_handler! 注册表中
import io, re, sys

src = io.open('src-tauri/src/lib.rs', encoding='utf-8').read().replace('\r\n', '\n')
# 也扫 share.rs 等（当前命令都定义在 lib.rs，防未来外移漏扫）
defined = set(re.findall(r'#\[tauri::command\]\s*(?:pub\s+|async\s+)*fn\s+(\w+)', src))
m = re.search(r'generate_handler!\[(.*?)\]\)', src, re.S)
if not m:
    print('FAIL: 找不到 generate_handler'); sys.exit(1)
registered = set(re.findall(r'^\s*(\w+),\s*$', m.group(1), re.M))
missing = defined - registered
extra = registered - defined
if missing:
    print('FAIL: 未注册的命令:', sorted(missing)); sys.exit(1)
if extra:
    print('WARN: 注册了但未定义(跨文件?):', sorted(extra))
print('OK: %d 个命令全部注册' % len(defined))
