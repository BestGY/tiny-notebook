# -*- coding: utf-8 -*-
"""发布更新（v1.5.11 起，替代 PowerShell 版核心逻辑，避开 PS5.1 中文路径/参数编码坑）
用法: python scripts/publish_update.py "本次更新说明"
流程: 找安装包 → sha256 → openssl 签清单 → update.json 提交 master → exe 推 orphan 分支 downloads → push
"""
import base64, glob, hashlib, json, os, subprocess, sys, datetime, shutil

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OPENSSL = r"E:\soft\gyUtil\devUtils\Git\Git\usr\bin\openssl.exe"
KEYFILE = r"E:\AIWork\keys\tinynotebook-sign.key"
REPO = "https://gitee.com/bestgy2022/tiny-notebook"
CN = "\u5c0f\u5c0f\u8bb0\u5f55\u672c-\u6700\u65b0\u7248-setup.exe"  # 小小记录本-最新版-setup.exe


def sh(*args, **kw):
    r = subprocess.run(args, cwd=ROOT, capture_output=True, **kw)
    if r.returncode != 0:
        sys.stderr.write("FAIL: %s\n%s\n%s\n" % (" ".join(args[:4]), r.stdout.decode(errors='replace'), r.stderr.decode(errors='replace')))
        sys.exit(1)
    return r.stdout.decode(errors='replace').strip()


def main():
    notes = sys.argv[1] if len(sys.argv) > 1 else ""
    conf = json.load(open(os.path.join(ROOT, "src-tauri", "tauri.conf.json"), encoding="utf-8"))
    ver = conf["version"]
    pats = [
        os.path.join(ROOT, "src-tauri", "target", "release", "bundle", "nsis", "*_%s_x64-setup.exe" % ver),
    ]
    hits = [p for pat in pats for p in glob.glob(pat)]
    if not hits:
        sys.exit("未找到 v%s 安装包，请先 cargo tauri build" % ver)
    setup = hits[0]
    print("包:", os.path.basename(setup.encode('utf-8', 'surrogateescape').decode('mbcs', 'replace')) if False else setup)

    if not os.path.exists(KEYFILE):
        sys.exit("签名私钥不存在: %s（从U盘恢复后重试）" % KEYFILE)

    data = open(setup, "rb").read()
    digest = hashlib.sha256(data).hexdigest()
    url = "%s/raw/downloads/latest-setup.exe" % REPO
    released = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")

    upd = os.path.join(ROOT, "updates")
    os.makedirs(upd, exist_ok=True)
    shutil.copyfile(setup, os.path.join(upd, "latest-setup.exe"))
    shutil.copyfile(setup, os.path.join(upd, CN))

    # 签名：消息与 lib.rs verify_manifest_signature 严格一致
    msg = "%s|%s|%s|%s|%s" % (ver, url, digest, notes, released)
    tmpmsg = os.path.join(upd, "_sig.msg")
    tmpsig = tmpmsg + ".bin"
    with open(tmpmsg, "wb") as f:
        f.write(msg.encode("utf-8"))
    subprocess.run([OPENSSL, "pkeyutl", "-sign", "-inkey", KEYFILE, "-rawin", "-in", tmpmsg, "-out", tmpsig], check=True)
    sig = base64.b64encode(open(tmpsig, "rb").read()).decode()
    os.remove(tmpmsg); os.remove(tmpsig)

    manifest = {"version": ver, "url": url, "sha256": digest, "notes": notes, "released": released, "sig": sig}
    with open(os.path.join(upd, "update.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, ensure_ascii=False, indent=2)
    print("签名清单已生成  sig=%s…" % sig[:16])

    # master：提交 update.json + 当前全部改动（add -A，exe 已被 .gitignore 排除）
    sh("git", "add", "-A")
    subprocess.run(["git", "rm", "--cached", "--ignore-unmatch", "updates/latest-setup.exe"], cwd=ROOT, capture_output=True)
    subprocess.run(["git", "rm", "--cached", "--ignore-unmatch", "updates/" + CN], cwd=ROOT, capture_output=True)
    # 无暂存差异时跳过提交（例如刚由本脚本生成）
    if subprocess.run(["git", "diff", "--cached", "--quiet"], cwd=ROOT).returncode != 0:
        sh("git", "commit", "-m", "发布更新 v%s（清单已签名；exe 走 downloads 分支）" % ver)

    # downloads orphan 分支：plumbing 整替换（不依赖 shell 的中文路径）
    g = "git"
    b1 = sh(g, "hash-object", "-w", "updates/latest-setup.exe")
    b2 = sh(g, "hash-object", "-w", "updates/" + CN)
    proc = subprocess.run([g, "mktree"], cwd=ROOT, input=("100644 blob %s\tlatest-setup.exe\n100644 blob %s\t%s\n" % (b1, b2, CN)).encode("utf-8"), capture_output=True)
    if proc.returncode != 0:
        sys.exit("mktree 失败: " + proc.stderr.decode(errors='replace'))
    tree = proc.stdout.decode().strip()
    proc = subprocess.run([g, "commit-tree", tree, "-m", "downloads v%s" % ver], cwd=ROOT, capture_output=True)
    cmt = proc.stdout.decode().strip()
    if proc.returncode != 0 or not cmt:
        sys.exit("commit-tree 失败: " + proc.stderr.decode(errors='replace'))
    sh(g, "update-ref", "refs/heads/downloads", cmt)

    sh(g, "push", "origin", "master")
    sh(g, "push", "origin", "downloads", "--force")
    print("已发布 v%s  sha256=%s…" % (ver, digest[:12]))


if __name__ == "__main__":
    main()
