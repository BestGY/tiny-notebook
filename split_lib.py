# -*- coding: utf-8 -*-
"""lib.rs 模块化拆分：按顶层项解析→分派→生成模块→重写 lib.rs。纯移动不改逻辑。"""
import io, os, re

SRC = r"E:\AIWork\QoderWorkFile\diary\diary-rs\src-tauri\src"
p = os.path.join(SRC, 'lib.rs')
raw = io.open(p, 'rb').read().decode('utf-8')
assert '\r\n' in raw
lines = raw.replace('\r\n', '\n').split('\n')

# ── 1. 切顶层块 ──
ITEM_START = re.compile(r'^(use |extern crate |mod |pub fn |fn |pub struct |struct |pub\(crate\) struct |impl |pub const |const |pub static |static |#\[|/// |//! |// ──)')

def item_name(chunk):
    for ln in chunk:
        m = re.match(r'^(?:pub(?:\([^)]*\))? )?(?:async )?fn (\w+)', ln)
        if m: return ('fn', m.group(1))
        m = re.match(r'^(?:pub(?:\([^)]*\))? )?struct (\w+)', ln)
        if m: return ('struct', m.group(1))
        m = re.match(r'^impl (\w+)', ln)
        if m: return ('impl', m.group(1))
        m = re.match(r'^(?:pub(?:\([^)]*\))? )?(?:const|static) (\w+)', ln)
        if m: return ('const', m.group(1))
        m = re.match(r'^(?:pub(?:\([^)]*\))? )?mod (\w+)', ln)
        if m: return ('mod', m.group(1))
        m = re.match(r'^use (?:crate::|std::|tauri|auth|zeroize)?([\w:]+);', ln)
        if m: return ('use', ln)
    return (None, None)

def brace_end(i):
    """从行 i 起消费到该顶层项结束（含属性/注释头已在 chunk 里）。返回结束行(不含)。"""
    depth = 0
    seen_brace = False
    j = i
    while j < len(lines):
        ln = lines[j]
        depth += ln.count('{') - ln.count('}')
        if '{' in ln: seen_brace = True
        if seen_brace and depth <= 0:
            return j + 1
        if not seen_brace and ln.rstrip().endswith((';',)) and not ln.lstrip().startswith('//'):
            return j + 1
        j += 1
    return len(lines)

chunks = []  # (kind, name, text, start)
i = 0
pending = []  # 注释/属性/空行缓冲
while i < len(lines):
    ln = lines[i]
    if ln.startswith('//') or ln.startswith('#[') or ln.strip() == '' or ln.startswith('///') or ln.startswith('//!'):
        # 属性行可能带块（cfg(test) mod）——属性本身进缓冲
        pending.append(ln)
        i += 1
        continue
    m = re.match(r'^(use |extern crate |mod |pub fn |fn |pub struct |pub\(crate\) struct |struct |impl |pub const |const |pub static |static |pub\(crate\) fn |pub\(crate\) const )', ln)
    if m:
        end = brace_end(i)
        body = pending + lines[i:end]
        k, n = item_name(lines[i:end])
        chunks.append((k, n, '\n'.join(body), i))
        pending = []
        i = end
        continue
    # 其他行（罕见）并入缓冲
    pending.append(ln)
    i += 1
tail = '\n'.join(pending)

print('parsed chunks:', len(chunks))
for k, n, _, st in chunks:
    if k in (None, 'use'): continue

# ── 2. 分派表 ──
ASSIGN = {
 'state': ['AppState','ThrottleStatus','AppInfo','lock_state','roll_backup','install_panic_hook','chrono_now'],
 'encoding': ['b64_encode','b64_decode'],
 'platform': ['WDA_EXCLUDEFROMCAPTURE','clear_clipboard','set_capture_protect','SINGLE_INSTANCE_PORT','enforce_single_instance','msg_box','dpapi','read_keyfile','write_keyfile','flush_on_exit','cleanup_update_tmp','SetWindowDisplayAffinity'],
 'vault': ['vault_exists','create_vault','unlock','save_content','lock_vault','get_throttle_status','check_password_strength','get_app_info','finish_close','app_ready','change_master_password'],
 'backup': ['has_backup','restore_backup'],
 'migration': ['export_migration_package','import_migration_package','has_preimport_backup','restore_preimport_backup'],
 'settings': ['DEFAULT_UPDATE_URL','AppSettings','settings_path','load_settings','get_settings','set_settings'],
 'share': ['ShareStatus','load_contacts','save_contacts','share_status','share_init','share_add_contact','share_remove_contact','share_encrypt','share_decrypt','share_reset'],
 'keyfile': ['KeyfileStatus','keyfile_status','keyfile_enable','keyfile_disable'],
 'update': ['RemoteUpdate','check_remote_update','download_and_install','UpdateInfo','extract_version','current_version','check_local_update','verify_manifest_signature','install_update','install_local_update','update_tests'],
}
name2mod = {}
for mod, names in ASSIGN.items():
    for n in names: name2mod[n] = mod

groups = {m: [] for m in ASSIGN}
keep = []
unassigned = []
for k, n, text, st in chunks:
    if k == 'use':
        keep.append(text); continue
    if n is None:
        keep.append(text); continue
    mod = name2mod.get(n)
    if k == 'impl' and n == 'AppState': mod = 'state'
    if mod:
        groups[mod].append((k, n, text))
        if k == 'mod' and n == 'dpapi':
            pass
    else:
        unassigned.append((k, n, st))
        keep.append(text)
print('unassigned:', unassigned)

# ── 3. 可见性/引用改写 ──
def make_pub(text, mod):
    out = []
    for ln in text.split('\n'):
        m = re.match(r'^fn (\w+)', ln)
        if m:
            name = m.group(1)
            if name in ('chrono_now','b64_encode','b64_decode','lock_state','roll_backup','install_panic_hook','read_keyfile','write_keyfile','flush_on_exit','cleanup_update_tmp','settings_path','load_settings','install_update','extract_version','current_version','enforce_single_instance','msg_box','verify_manifest_signature','load_contacts','save_contacts','settings_path'):
                ln = 'pub(crate) fn ' + name + ln[len('fn '+name):]
            else:
                ln = 'pub fn ' + name + ln[len('fn '+name):]
        m = re.match(r'^struct (\w+)', ln)
        if m: ln = 'pub(crate) struct ' + m.group(1) + ln[len('struct '+m.group(1)):]
        m = re.match(r'^const (\w+)', ln)
        if m and m.group(1) in ('DEFAULT_UPDATE_URL','WDA_EXCLUDEFROMCAPTURE','SINGLE_INSTANCE_PORT'):
            ln = 'pub(crate) const ' + ln[len('const '):]
        m = re.match(r'^impl Default for ', ln)
        if m: ln = ln  # impl 不需可见性
        m = re.match(r'^impl (\w+)', ln)
        if m: ln = ln
        out.append(ln)
    t = '\n'.join(out)
    # AppState 字段补 pub(crate)
    if mod == 'state':
        t = re.sub(r'^(    /// [^\n]*\n)?(    )(\w+): ', lambda mm: (mm.group(1) or '') + '    pub(crate) ' + mm.group(3) + ': ', t, flags=re.M)
    return t

HEADERS = {
'state': '''// 应用状态与会话态（自 lib.rs 拆分，v1.5.13）
use crate::crypto;
use crate::share;
use std::path::PathBuf;
use std::sync::Mutex;
use zeroize::Zeroize;
''',
'encoding': '''// base64 编解码（自 lib.rs 拆分，v1.5.13）
''',
'platform': '''// Windows 平台层：防截屏/剪贴板/单实例/DPAPI/退出落盘（自 lib.rs 拆分，v1.5.13）
use crate::crypto;
use crate::encoding::{b64_decode, b64_encode};
use crate::state::{lock_state, AppState};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Manager, State};
use zeroize::Zeroize;
''',
'vault': '''// 密码库核心命令：建库/解锁/保存/锁定/改密/关窗（自 lib.rs 拆分，v1.5.13）
use crate::auth::AuthManager;
use crate::crypto;
use crate::platform::{flush_on_exit, read_keyfile};
use crate::share;
use crate::state::{lock_state, AppState, ThrottleStatus, AppInfo};
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};
use zeroize::Zeroize;
''',
'backup': '''// 备份命令（自 lib.rs 拆分，v1.5.13）
use crate::crypto;
use crate::state::{lock_state, AppState};
use std::sync::Mutex;
use tauri::State;
''',
'migration': '''// 迁移包命令（自 lib.rs 拆分，v1.5.13）
use crate::auth::AuthManager;
use crate::crypto;
use crate::encoding::{b64_decode, b64_encode};
use crate::state::{lock_state, roll_backup, AppState};
use std::sync::Mutex;
use tauri::State;
''',
'settings': '''// 应用设置（自 lib.rs 拆分，v1.5.13）
use crate::state::{lock_state, AppState};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::State;
''',
'share': '''// 安全分享命令（自 lib.rs 拆分，v1.5.13）——密码学实现在 crate::share
use crate::crypto;
use crate::share as share_crypto;
use crate::state::{lock_state, AppState};
use std::sync::Mutex;
use tauri::State;
''',
'keyfile': '''// 二因子密钥文件命令（自 lib.rs 拆分，v1.5.13）
use crate::crypto;
use crate::platform::{read_keyfile, write_keyfile};
use crate::share;
use crate::state::{lock_state, roll_backup, AppState};
use std::sync::Mutex;
use tauri::State;
use zeroize::Zeroize;
''',
'update': '''// 更新链：远程清单/下载/本地扫描/安装/验签（自 lib.rs 拆分，v1.5.13）
use crate::commands::settings::load_settings;
use crate::encoding::b64_decode;
use crate::platform::flush_on_exit;
use crate::state::{lock_state, AppState};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};
''',
}

os.makedirs(os.path.join(SRC, 'commands'), exist_ok=True)

for mod, items in groups.items():
    if not items: continue
    body = []
    for k, n, text in items:
        body.append(make_pub(text, mod))
    content = HEADERS[mod] + '\n' + '\n\n'.join(body) + '\n'
    # share.rs 命令文件里裸 share:: → share_crypto::（避免与模块名冲突）
    if mod == 'share':
        content = re.sub(r'(?<!crate::)(?<!\.)\bshare::', 'share_crypto::', content)
    fp = os.path.join(SRC, 'commands', mod + '.rs') if mod not in ('state','encoding','platform') else os.path.join(SRC, mod + '.rs')
    io.open(fp, 'wb').write(content.replace('\n', '\r\n').encode('utf-8'))
    print('wrote', fp, len(content.split('\n')), 'lines')

# commands/mod.rs
io.open(os.path.join(SRC, 'commands', 'mod.rs'), 'wb').write(
 ('// IPC 命令模块（自 lib.rs 拆分，v1.5.13）\npub mod vault;\npub mod backup;\npub mod migration;\npub mod settings;\npub mod share;\npub mod keyfile;\npub mod update;\n').replace('\n','\r\n').encode('utf-8'))

# ── 4. 重写 lib.rs ──
cmd_mod = {'vault_exists':'vault','create_vault':'vault','unlock':'vault','save_content':'vault','lock_vault':'vault','get_throttle_status':'vault','check_password_strength':'vault','get_app_info':'vault','finish_close':'vault','app_ready':'vault','change_master_password':'vault','has_backup':'backup','restore_backup':'backup','export_migration_package':'migration','import_migration_package':'migration','has_preimport_backup':'migration','restore_preimport_backup':'migration','get_settings':'settings','set_settings':'settings','share_status':'share','share_init':'share','share_add_contact':'share','share_remove_contact':'share','share_encrypt':'share','share_decrypt':'share','share_reset':'share','keyfile_status':'keyfile','keyfile_enable':'keyfile','keyfile_disable':'keyfile','check_local_update':'update','check_remote_update':'update','download_and_install':'update','install_local_update':'update','set_capture_protect':'platform','clear_clipboard':'platform'}

new_lib = []
for text in keep:
    for ln in text.split('\n'):
        m = re.match(r'^            (\w+),$', ln)
        if m and m.group(1) in cmd_mod:
            mod = cmd_mod[m.group(1)]
            prefix = 'commands' if mod in cmd_mod.values() and mod not in ('platform',) else 'platform'
            new_lib.append('            %s::%s::%s,' % (prefix, mod, m.group(1)) if mod != 'platform' else '            platform::%s,' % m.group(1))
        else:
            new_lib.append(ln)
lib_text = '\n'.join(new_lib)
# 顶部补 mod/use 声明
lib_text = lib_text.replace('mod auth;\nmod crypto;', 'mod auth;\nmod commands;\nmod crypto;\nmod encoding;\nmod platform;\nmod state;', 1)
lib_text = lib_text.replace('use auth::AuthManager;\n', 'use state::AppState;\n', 1)
io.open(p, 'wb').write(lib_text.replace('\n', '\r\n').encode('utf-8'))
print('lib.rs rewritten:', len(lib_text.split('\n')), 'lines')
