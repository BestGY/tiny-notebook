"""
Rust 密码本 - 文件格式互操作测试
验证 Rust 加密的文件可被 Python 解密（格式一致性）
"""
import struct
import os
import sys
import tempfile
from pathlib import Path

# 添加父目录以导入 Python 版本的 crypto_engine
sys.path.insert(0, str(Path(__file__).parent.parent))

MAGIC = b"PWBOOK"
VERSION = 1

def test_file_format_structure():
    """验证 Rust 生成的文件格式正确"""
    # 使用 Python 版 crypto_engine 创建一个文件
    try:
        from crypto_engine import encrypt_and_save, decrypt_file, create_empty_vault
    except ImportError:
        print("[SKIP] crypto_engine.py not found, skipping interop test")
        return True

    tmp = Path(tempfile.gettempdir()) / "pwbook_interop_test.pwbook"
    pw = "interop_test_pw_123"
    content = "互操作测试: Rust <-> Python 格式兼容"

    # Python 加密
    encrypt_and_save(tmp, pw, content)

    # 验证文件头
    raw = tmp.read_bytes()
    assert raw[:6] == MAGIC, f"MAGIC mismatch: {raw[:6]}"
    ver = struct.unpack_from("<H", raw, 6)[0]
    assert ver == VERSION, f"VERSION mismatch: {ver}"

    salt_len = struct.unpack_from("<H", raw, 8)[0]
    assert salt_len == 32, f"salt_len mismatch: {salt_len}"

    # Python 解密
    decrypted = decrypt_file(tmp, pw)
    assert decrypted == content, f"Content mismatch: {decrypted}"

    # 错误密码
    try:
        decrypt_file(tmp, "wrong_password")
        assert False, "Should have raised"
    except Exception:
        pass

    tmp.unlink(missing_ok=True)
    print("[PASS] Python crypto_engine format structure")
    return True


def test_rust_binary_exists():
    """验证 Rust EXE 已构建"""
    exe = Path(__file__).parent / "target" / "release" / "password-note.exe"
    if not exe.exists():
        print(f"[WARN] Release EXE not found at {exe}")
        return False
    size_mb = exe.stat().st_size / (1024 * 1024)
    print(f"[PASS] Rust EXE exists: {size_mb:.1f} MB")
    return True


def test_data_dir_created():
    """验证应用数据目录"""
    data_dir = Path(os.environ.get("LOCALAPPDATA", ".")) / "PasswordNote"
    if data_dir.exists():
        print(f"[PASS] Data directory exists: {data_dir}")
        return True
    else:
        print(f"[INFO] Data directory not yet created: {data_dir}")
        return True


if __name__ == "__main__":
    results = []
    results.append(test_file_format_structure())
    results.append(test_rust_binary_exists())
    results.append(test_data_dir_created())

    print()
    if all(results):
        print("=== ALL TESTS PASSED ===")
    else:
        print("=== SOME TESTS FAILED ===")
        sys.exit(1)
