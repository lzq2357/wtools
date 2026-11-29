<script lang="ts">
  import { onMount } from "svelte";
  import { MergeView } from "@codemirror/merge";
  import { EditorView } from "@codemirror/view";
  import {
    diff as jsonDiff,
    expandNested,
    parse,
    preview,
    smartParse,
    unescapeText,
    stringify,
    type DiffEntry,
    type JNode,
    type ParseResult,
  } from "../lib/json/core";
  import { baseExtensions, debounce, pastedWhole, setDoc, store } from "../lib/json/editor";
  import { api } from "../lib/api";
  import { closeOnEscape, onOpen, isPrimary } from "../lib/toolWindow";
  import { fail, notify } from "../lib/feedback.svelte";
  import Toast from "../lib/Toast.svelte";

  type Side = "a" | "b";
  type Ok = Extract<ParseResult, { ok: true }>;
  type Pending = { left: string | null; right: string | null };
  /** 文本模式下的一处差异（按行），和 JSON 模式的 DiffEntry 并列 */
  type LineChange = { kind: "added" | "removed" | "changed"; lineA: number; lineB: number; preview: string };

  let host: HTMLDivElement;
  let mv: MergeView;

  let sortKeys = $state(store.get("diffSort", "1") === "1");
  let collapse = $state(store.get("diffCollapse") === "1");
  let listOpen = $state(store.get("diffList", "1") === "1");
  let ra = $state<ParseResult | null>(null);
  let rb = $state<ParseResult | null>(null);
  let entries = $state<DiffEntry[]>([]);
  let lineChanges = $state<LineChange[]>([]);
  let textEqual = $state(false);
  let selected = $state(-1);

  const COLLAPSE = { margin: 3, minSize: 6 };
  const LIMIT = 2000;

  /** 两侧都是 JSON 才进 JSON 模式：按键路径比，键顺序不算差异 */
  const jsonMode = $derived(!!ra?.ok && !!rb?.ok);

  $effect(() => store.set("diffSort", sortKeys ? "1" : "0"));
  $effect(() => store.set("diffList", listOpen ? "1" : "0"));
  $effect(() => {
    store.set("diffCollapse", collapse ? "1" : "0");
    mv?.reconfigure({ collapseUnchanged: collapse ? COLLAPSE : undefined });
  });

  const ed = (s: Side) => (s === "a" ? mv.a : mv.b);
  const text = (s: Side) => ed(s).state.doc.toString();
  /** 统一格式：2 空格缩进，可选键排序；同时记录每个路径所在行 */
  const canon = (node: JNode) => {
    const lines = new Map<string, number>();
    return { text: stringify(node, { indent: "  ", sortKeys }, lines), lines };
  };

  /** 文本模式：把 MergeView 算好的差异块换算成行号，当明细列出来 */
  function readChunks(): LineChange[] {
    const out: LineChange[] = [];
    for (const c of mv.chunks) {
      const docA = mv.a.state.doc;
      const docB = mv.b.state.doc;
      const lines = (doc: typeof docA, from: number, to: number) =>
        to > from ? doc.lineAt(Math.min(to, doc.length) - 1).number - doc.lineAt(from).number + 1 : 0;
      const nA = lines(docA, c.fromA, c.toA);
      const nB = lines(docB, c.fromB, c.toB);
      const lineA = docA.lineAt(Math.min(c.fromA, docA.length)).number;
      const lineB = docB.lineAt(Math.min(c.fromB, docB.length)).number;
      const first = (doc: typeof docA, from: number) => doc.lineAt(Math.min(from, doc.length)).text.trim();
      out.push({
        kind: nA === 0 ? "added" : nB === 0 ? "removed" : "changed",
        lineA,
        lineB,
        preview: nA === 0 ? first(docB, c.fromB) : first(docA, c.fromA),
      });
      if (out.length >= LIMIT) break;
    }
    return out;
  }

  const recompute = debounce(() => {
    const A = text("a");
    const B = text("b");
    ra = A.trim() ? smartParse(A) : null;
    rb = B.trim() ? smartParse(B) : null;
    textEqual = A === B;
    // 不是 JSON 不算错：这是文本对比，解析不了就按纯文本比，不弹红字
    entries = ra?.ok && rb?.ok ? jsonDiff(ra.node, rb.node, LIMIT) : [];
    lineChanges = ra?.ok && rb?.ok ? [] : readChunks();
    if (!reformatting) selected = -1;
    reformatting = false;
  }, 250);

  /**
   * 只有第一扇窗管存档。另开的几扇要是也往同一份里写，就是几扇窗互相覆盖，
   * 下次打开拿到的是最后动过的那扇的内容——不如说清楚：另开的是临时的，关了就没
   */
  const primary = isPrimary("diff");

  const save = debounce(() => {
    if (!primary) return;
    store.set("diffA", text("a"));
    store.set("diffB", text("b"));
    store.set("diffAt", String(Date.now()));
  }, 600);

  /** 上次动过这个窗口是多久以前（毫秒）。没动过就当很久很久以前 */
  const idleMs = () => Date.now() - Number(store.get("diffAt", "0"));

  /**
   * 搁久了就把两边清空，和搜索框「收起后保留现场 N 秒」是同一条规矩。
   *
   * 工具窗口关掉就销毁，内容是存在 localStorage 里的——不清的话，
   * 下周再打开还是上次那两段，每次都得先手动清空才能用。
   * 时限读的就是通用设置里那个值；配成 0（每次都从头开始）就是一开就空
   */
  async function clearIfStale() {
    const { resume_seconds } = await api.generalGet();
    if (primary && idleMs() >= resume_seconds * 1000) clear();
  }

  /**
   * 这次文档变化是不是我们自己在整理格式。
   *
   * 整理格式不改变内容的意思，「第 2 处差异」还是那一处，选中就该留着；
   * 只有用户真的改了内容，原来的第几处才不再成立
   */
  let reformatting = false;

  /** 把一侧整理成统一格式；不是 JSON 就原样留着 */
  function normalize(s: Side): Ok | null {
    const r = smartParse(text(s));
    if (!r.ok) return null;
    const c = canon(r.node).text;
    if (c !== text(s)) {
      reformatting = true;
      setDoc(ed(s), c, "input.format");
    }
    return r;
  }

  function formatBoth() {
    const bad: string[] = [];
    for (const s of ["a", "b"] as Side[]) {
      if (!text(s).trim()) continue;
      if (!normalize(s)) bad.push(s === "a" ? "左侧" : "右侧");
    }
    if (bad.length) fail(`${bad.join("、")}不是 JSON，保持原样`);
  }

  const sideName = (s: Side) => (s === "a" ? "左侧" : "右侧");

  // ---- 单侧的 JSON 整理。和 JSON 格式化窗口里那几个按钮是同一套逻辑，
  // 搬到这儿是因为要对比的东西常常一边是日志里抠出来的（转义过、嵌着字符串），
  // 一边是干净的——以前得先去 JSON 窗口各整理一遍再粘回来

  /** 只整理这一侧 */
  function formatSide(s: Side) {
    if (!text(s).trim()) return;
    if (!normalize(s)) fail(`${sideName(s)}不是 JSON，保持原样`);
  }

  /** 把值为 JSON 文本（或 Java toString）的字符串展开成对象，嵌在里面的字段才比得出差异 */
  function expandSide(s: Side) {
    const r = smartParse(text(s));
    if (!r.ok) return fail(`${sideName(s)}不是 JSON，没法展开`);
    const { node, count } = expandNested(r.node);
    if (!count) return notify(`${sideName(s)}没有可以展开的字符串`);
    setDoc(ed(s), canon(node).text, "input.format");
    notify(`${sideName(s)}已展开 ${count} 处嵌套 JSON`);
  }

  /** 去掉 \" 这类转义；去完是 JSON 就顺手格式化 */
  function unescapeSide(s: Side) {
    const raw = text(s);
    if (!raw.trim()) return;
    const u = unescapeText(raw);
    const r = parse(u);
    const next = r.ok ? canon(r.node).text : u;
    if (next === raw) return notify(`${sideName(s)}没有需要去掉的转义`);
    setDoc(ed(s), next, "input.format");
    notify(r.ok ? `${sideName(s)}已去转义并格式化` : `${sideName(s)}已去转义`);
  }

  function swap() {
    const A = text("a");
    setDoc(mv.a, text("b"));
    setDoc(mv.b, A);
    mv.a.focus();
  }

  function clear() {
    setDoc(mv.a, "");
    setDoc(mv.b, "");
    // 焦点交回编辑器。改动本身进了 CodeMirror 的撤销栈，但点完按钮焦点在按钮上，
    // ⌘Z 根本到不了编辑器——粘了半天的两段内容就这么没了，还撤不回来
    mv.a.focus();
  }

  /** 逐处看差异：从当前这处往前 / 往后挪一格，到头了绕回去 */
  function step(delta: number) {
    if (!shown) return;
    jump(selected < 0 ? (delta > 0 ? 0 : shown - 1) : (selected + delta + shown) % shown);
    listOpen = true;
  }

  /** 滚动并选中某一行 */
  function mark(view: EditorView, line: number | undefined, scroll: boolean) {
    if (line === undefined || line < 1 || line > view.state.doc.lines) return;
    const l = view.state.doc.line(line);
    view.dispatch({
      selection: { anchor: l.from, head: l.to },
      effects: scroll ? EditorView.scrollIntoView(l.from, { y: "center" }) : [],
    });
  }

  /** 点差异项跳转。JSON 模式按路径定位，文本模式直接用行号 */
  function jump(i: number) {
    selected = i;
    if (!jsonMode) {
      const c = lineChanges[i];
      mark(mv.a, c.lineA, c.kind !== "added");
      mark(mv.b, c.lineB, c.kind === "added");
      return;
    }
    const e = entries[i];
    const a = normalize("a");
    const b = normalize("b");
    if (!a || !b) return;
    const la = canon(a.node).lines.get(e.path);
    const lb = canon(b.node).lines.get(e.path);
    mark(mv.a, la === undefined ? undefined : la + 1, e.kind !== "added");
    mark(mv.b, lb === undefined ? undefined : lb + 1, e.kind === "added");
  }

  /** 是 JSON 就顺手格式化，不是就原样——这正是「自动识别」要做的事 */
  const tidy = (t: string) => {
    const r = smartParse(t);
    return r.ok ? canon(r.node).text : t;
  };

  /** 载入外部内容：同时给了右侧就左右各放一份；否则先填左侧，左侧有内容再填右侧 */
  function load(p: Pending | null) {
    if (!p?.left) return;
    if (p.right != null) {
      setDoc(mv.a, tidy(p.left));
      setDoc(mv.b, tidy(p.right));
      notify("已载入两侧");
      return;
    }
    const next = tidy(p.left);
    if (!text("a").trim()) setDoc(mv.a, next);
    else setDoc(mv.b, next);
    notify("已载入");
  }

  const kindLabel = { added: "新增", removed: "删除", changed: "修改" };
  const shown = $derived(jsonMode ? entries.length : lineChanges.length);
  const counts = $derived.by(() => {
    const list: { kind: string }[] = jsonMode ? entries : lineChanges;
    return {
      added: list.filter((e) => e.kind === "added").length,
      removed: list.filter((e) => e.kind === "removed").length,
      changed: list.filter((e) => e.kind === "changed").length,
    };
  });

  onMount(() => {
    const ext = (s: Side) => [
      ...baseExtensions(),
      EditorView.updateListener.of((u) => {
        if (!u.docChanged) return;
        recompute();
        save();
        // 粘贴替换了整侧内容：是 JSON 就自动格式化，免得缩进差异淹没真正的差异
        if (pastedWhole(u)) setTimeout(() => normalize(s));
      }),
    ];
    mv = new MergeView({
      a: { doc: primary ? store.get("diffA") : "", extensions: ext("a") },
      b: { doc: primary ? store.get("diffB") : "", extensions: ext("b") },
      parent: host,
      highlightChanges: true,
      gutter: true,
      collapseUnchanged: collapse ? COLLAPSE : undefined,
      diffConfig: { timeout: 2000 },
    });
    recompute();
    mv.a.focus();

    // 先按「保留现场」的时限决定要不要清空，再挂上开窗参数的监听——
    // 顺序反了会把刚传进来的两段又清掉
    let offOpen = () => {};
    clearIfStale().then(() => (offOpen = onOpen<Pending>("diff", load)));
    const offKeys = closeOnEscape("diff", (e) => {
      // 挨个看差异是这个窗口的主要动作，不该只有鼠标一条路。
      // ⌘J 没被 CodeMirror 的默认键位占着（⌘G / F3 是查找下一个）
      if (!e.metaKey || e.key.toLowerCase() !== "j") return;
      e.preventDefault();
      step(e.shiftKey ? -1 : 1);
    });
    return () => {
      offOpen();
      offKeys();
      mv.destroy();
    };
  });
</script>

<div class="app">
  <div class="tab">
    <div class="bar toolbar">
      <button class="btn sm primary" onclick={formatBoth} title="两侧按 JSON 整理成相同格式；不是 JSON 的保持原样">
        格式化两侧
      </button>
      {#if jsonMode}
        <label class="check" title="格式化时按键名排序，键顺序不同不算差异">
          <input type="checkbox" bind:checked={sortKeys} />键排序
        </label>
      {/if}
      <label class="check"><input type="checkbox" bind:checked={collapse} />折叠相同内容</label>
      <span class="vsep"></span>
      <button class="btn sm" onclick={() => step(-1)} disabled={!shown} title="⇧⌘J">上一处</button>
      <button class="btn sm" onclick={() => step(1)} disabled={!shown} title="⌘J">下一处</button>
      <span class="vsep"></span>
      <button class="btn sm" onclick={swap}>交换左右</button>
      <button class="btn sm" onclick={clear}>清空</button>
      <span class="spacer"></span>
      {#if !primary}
        <!-- 另开的几扇不存档（见 primary）。不说的话，关掉再开发现内容没了会以为是丢了 -->
        <span class="badge" title="只有第一扇文本对比窗口会记住内容；另开的这扇关闭后不保留">
          临时窗口 · 关闭后不保留
        </span>
      {/if}
      {#if !ra && !rb}
        <span class="muted">在左右两侧分别粘贴要对比的内容</span>
      {:else if textEqual}
        <span class="ok">✓ 两侧完全相同</span>
      {:else if jsonMode && !shown}
        <span class="ok">✓ 内容一致（只有格式或键顺序不同）</span>
      {:else if !shown}
        <span class="ok">✓ 两侧完全相同</span>
      {:else}
        <span>
          <span class="muted">{jsonMode ? "JSON 对比" : "文本对比"}</span>
          {shown >= LIMIT ? `超过 ${LIMIT}` : shown} 处差异：
          <span class="k-added">新增 {counts.added}</span> ·
          <span class="k-removed">删除 {counts.removed}</span> ·
          <span class="k-changed">修改 {counts.changed}</span>
        </span>
      {/if}
    </div>

    <div class="labels">
      {#each [["a", "左侧（原始）"], ["b", "右侧（对比）"]] as const as [s, name] (s)}
        <div class="side">
          <span>{name}</span>
          <span class="spacer"></span>
          <button class="mini" onclick={() => formatSide(s)} title="只把这一侧按 JSON 整理">格式化</button>
          <button class="mini" onclick={() => expandSide(s)} title="把值为 JSON 文本或 Java toString 的字符串展开成对象">
            展开嵌套
          </button>
          <button class="mini" onclick={() => unescapeSide(s)} title={'去掉 \\" 等转义；去完是 JSON 就顺手格式化'}>
            去转义
          </button>
          <button class="mini" onclick={() => api.jsonOpen(text(s)).catch(fail)} title="把这一侧送到 JSON 格式化窗口，那边有压缩、Unicode 转换等更多工具">
            在 JSON 工具中打开
          </button>
        </div>
      {/each}
    </div>
    <div class="merge" bind:this={host}></div>

    {#if shown}
      <div class="diff-list" class:open={listOpen}>
        <button class="diff-head" onclick={() => (listOpen = !listOpen)}>
          {listOpen ? "▾" : "▸"} 差异明细
          <span class="muted">
            （{jsonMode
              ? "按路径列出，点击跳转；对象不区分键顺序，数组按下标对比"
              : "按行列出，点击跳转"}）
          </span>
        </button>
        {#if listOpen}
          <div class="rows">
            {#if jsonMode}
              {#each entries as e, i (e.path + e.kind)}
                <button class="row" class:sel={i === selected} onclick={() => jump(i)}>
                  <span class="kind k-{e.kind}">{kindLabel[e.kind]}</span>
                  <span class="path">{e.path}</span>
                  <span class="vals">
                    {#if e.kind === "changed"}
                      <span class="old">{preview(e.left)}</span> → <span class="new">{preview(e.right)}</span>
                    {:else if e.kind === "removed"}
                      <span class="old">{preview(e.left)}</span>
                    {:else}
                      <span class="new">{preview(e.right)}</span>
                    {/if}
                  </span>
                </button>
              {/each}
            {:else}
              {#each lineChanges as c, i (c.kind + c.lineA + "-" + c.lineB)}
                <button class="row" class:sel={i === selected} onclick={() => jump(i)}>
                  <span class="kind k-{c.kind}">{kindLabel[c.kind]}</span>
                  <span class="path">第 {c.kind === "added" ? c.lineB : c.lineA} 行</span>
                  <span class="vals">{c.preview}</span>
                </button>
              {/each}
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </div>
</div>

<Toast />
