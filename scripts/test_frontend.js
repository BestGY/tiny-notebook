// 前端纯逻辑单元测试（v1.5.13 技术债-测试基建）
// 从 frontend/app.js 提取无 DOM 依赖的纯函数，node 直接跑断言。
// 用法: node scripts/test_frontend.js   （0=全过，非 0=失败，挂进发版检查）
// 覆盖: parseDocs(多标签/旧版迁移/损坏JSON/坏字段) serializeDocs findMatches(含Unicode边界) parseLocked(LOCKED契约) newTabId
const fs = require('fs');
const path = require('path');

const src = fs.readFileSync(path.join(__dirname, '..', 'frontend', 'app.js'), 'utf8').replace(/\r\n/g, '\n');

// ── 按大括号配平提取顶层函数（状态机跳过字符串/注释，防 '{' 字面量误计）──
function grab(name) {
  const re = new RegExp('(?:^|\\n)(function ' + name + '\\s*\\([^)]*\\)\\s*\\{)');
  const m = src.match(re);
  if (!m) throw new Error('函数未找到: ' + name + '（重构后请同步本测试）');
  const start = src.indexOf(m[1]);
  let i = start + m[1].length;
  let depth = 1;
  let st = 0; // 0=code 1=single 2=double 3=backtick 4=line-comment 5=block-comment
  while (i < src.length && depth > 0) {
    const c = src[i], n = src[i + 1];
    if (st === 0) {
      if (c === "'") st = 1;
      else if (c === '"') st = 2;
      else if (c === '`') st = 3;
      else if (c === '/' && n === '/') st = 4;
      else if (c === '/' && n === '*') st = 5;
      else if (c === '{') depth++;
      else if (c === '}') depth--;
    } else if (st === 1) {
      if (c === '\\') i++;
      else if (c === "'") st = 0;
    } else if (st === 2) {
      if (c === '\\') i++;
      else if (c === '"') st = 0;
    } else if (st === 3) {
      if (c === '\\') i++;
      else if (c === '`') st = 0;
    } else if (st === 4) {
      if (c === '\n') st = 0;
    } else if (st === 5) {
      if (c === '*' && n === '/') { st = 0; i++; }
    }
    i++;
  }
  return src.slice(start, i);
}

const code = ['parseDocs', 'serializeDocs', 'newTabId', 'parseLocked', 'findMatches'].map(grab).join('\n');
// serializeDocs 读模块级 docs 全局——沙箱注入同款变量与 setter
const sandbox = new Function('var docs = null; function setDocs(d){ docs = d; }\n' + code + '\nreturn {parseDocs, serializeDocs, setDocs, newTabId, parseLocked, findMatches};')();

let pass = 0, fail = 0;
function eq(actual, expected, msg) {
  const a = JSON.stringify(actual), e = JSON.stringify(expected);
  if (a === e) { pass++; }
  else { fail++; console.error('FAIL: %s\n  期望 %s\n  实际 %s', msg, e, a); }
}
function ok(cond, msg) { eq(!!cond, true, msg); }

const { parseDocs, serializeDocs, setDocs, newTabId, parseLocked, findMatches } = sandbox;

// ── parseDocs ──
// 1. 新版多标签 JSON 正常解析
let d = parseDocs(JSON.stringify({ __tnote: 1, active: 'b', tabs: [{ id: 'a', name: 'A', content: 'x' }, { id: 'b', name: 'B', content: 'y' }] }));
eq(d.tabs.length, 2, 'parseDocs: 两个标签');
eq(d.active, 'b', 'parseDocs: active 保留');
// 2. 旧版纯文本 → 自动迁移为默认标签
d = parseDocs('hello 世界');
eq(d.__tnote, 1, 'parseDocs: 迁移补标记');
eq(d.tabs.length, 1, 'parseDocs: 迁移单标签');
eq(d.tabs[0].content, 'hello 世界', 'parseDocs: 迁移保内容');
// 3. 空串/空值
d = parseDocs('');
eq(d.tabs[0].content, '', 'parseDocs: 空串');
d = parseDocs(null);
eq(d.tabs[0].content, '', 'parseDocs: null');
// 4. 损坏 JSON（以 { 开头但解析失败）→ 按纯文本迁移不崩溃
d = parseDocs('{broken json!!');
eq(d.tabs[0].content, '{broken json!!', 'parseDocs: 损坏JSON按文本迁移');
// 5. JSON 合法但非本格式（无 __tnote）→ 按文本迁移
d = parseDocs('{"foo":1}');
eq(d.tabs[0].content, '{"foo":1}', 'parseDocs: 非本格式JSON按文本迁移');
// 6. tabs 空数组 → 视为无效，迁移
d = parseDocs(JSON.stringify({ __tnote: 1, active: 'a', tabs: [] }));
eq(d.tabs.length, 1, 'parseDocs: 空tabs迁移');
// 7. 坏字段补默认（name 非字符串 / content 缺失 / active 指向不存在的 id）
d = parseDocs(JSON.stringify({ __tnote: 1, active: 'zzz', tabs: [{ id: 'a', name: 123 }] }));
eq(typeof d.tabs[0].name, 'string', 'parseDocs: 坏name补默认');
eq(d.tabs[0].content, '', 'parseDocs: 缺content补空');
eq(d.active, 'a', 'parseDocs: 坏active回退首标签');
// 8. 往返一致（serializeDocs 读模块级 docs 全局，先 setDocs 注入）
const doc = { __tnote: 1, active: 't1', tabs: [{ id: 't1', name: '默认', content: '中文\n换行' }] };
setDocs(doc);
eq(parseDocs(serializeDocs(doc)), doc, 'parseDocs/serializeDocs 往返一致');

// ── findMatches ──
eq(findMatches('abcabc', 'abc', true).length, 2, 'findMatches: 大小写敏感 2 处');
eq(findMatches('AbCab', 'abc', false).length, 1, 'findMatches: 忽略大小写 1 处');
eq(findMatches('aaa', 'aa', false).map(m => m.start), [0, 1], 'findMatches: 重叠匹配');
eq(findMatches('anything', '', false).length, 0, 'findMatches: 空查询');
// Unicode 边界（效率-3 回归）：İ 小写后码元变长 → 必须降级大小写敏感，索引仍指原串
const uni = 'Xİabc';
const ms = findMatches(uni, 'İ', false);
eq(ms.length, 1, 'findMatches: İ 命中 1 处');
eq(uni.slice(ms[0].start, ms[0].end), 'İ', 'findMatches: İ 索引对位原串');
// 大小写不敏感但码元等长的普通场景不受影响
eq(findMatches('Hello HELLO', 'hello', false).map(m => m.start), [0, 6], 'findMatches: 普通忽略大小写');

// ── parseLocked ──
let r = parseLocked('LOCKED:120|已锁定，请 120 秒后重试');
eq(r.locked, true, 'parseLocked: 识别 LOCKED');
eq(r.secs, 120, 'parseLocked: 提取秒数');
eq(r.text, '已锁定，请 120 秒后重试', 'parseLocked: 剥离前缀');
r = parseLocked('LOCKED:600|错误次数过多，已锁定 10 分钟');
eq(r.locked && r.secs === 600, true, 'parseLocked: 触发锁定场景');
r = parseLocked('无法解锁（主密码错误）（剩余 3 次机会）');
eq(r.locked, false, 'parseLocked: 普通错误不误判');
r = parseLocked('LOCKED:abc|无数字');
eq(r.locked && r.secs === 0, true, 'parseLocked: 坏秒数容错');

// ── newTabId ──
const id1 = newTabId(), id2 = newTabId();
ok(id1 !== id2, 'newTabId: 唯一性');
ok(/^t/.test(id1), 'newTabId: t 前缀');

console.log('前端纯逻辑测试: %d 通过, %d 失败', pass, fail);
process.exit(fail ? 1 : 0);
