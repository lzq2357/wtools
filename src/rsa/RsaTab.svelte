<script lang="ts">
  import { onMount } from "svelte";
  import { api, type RsaKey, type RsaImport } from "../lib/api";
  import { fail, notify } from "../lib/feedback.svelte";

  let keys = $state<RsaKey[]>([]);
  /** 正在编辑的条目；name 已存在表示「替换私钥」而不是新增 */
  let editing = $state<{ name: string; replacing: boolean } | null>(null);
  let pem = $state("");
  /** 实时校验的结果：位数 / null = 解析不了 / undefined = 还没结果 */
  let bits = $state<number | null | undefined>(undefined);
  /** 密钥文件的位置，说明文字里标出来 */
  let keyFile = $state("");
  /** 待确认删除的密钥名——私钥删掉就没了，不给一次点击就执行的机会 */
  let pendingDelete = $state<string | null>(null);
  /** 要导入的文件，记在配置里；下次打开直接填好 */
  let importPath = $state("");
  let importing = $state(false);
  let nameBox = $state<HTMLInputElement>();

  const canSave = $derived(!!editing && editing.name.trim() !== "" && bits != null);

  async function load() {
    keys = await api.rsaKeys();
  }

  /** 边输边验，比「点了保存才告诉你粘错了」省事。只保留最后一次请求的结果 */
  let seq = 0;
  $effect(() => {
    const value = pem.trim();
    const id = ++seq;
    if (!value) {
      bits = undefined;
      return;
    }
    api
      .rsaCheckKey(value)
      .then((b) => id === seq && (bits = b))
      .catch(() => id === seq && (bits = null));
  });

  function startAdd() {
    editing = { name: "", replacing: false };
    pem = "";
    bits = undefined;
    
    queueMicrotask(() => nameBox?.focus());
  }

  /** 替换已有密钥的内容。私钥不回显，只能整段覆盖 */
  function startReplace(name: string) {
    editing = { name, replacing: true };
    pem = "";
    bits = undefined;
    
  }

  async function paste() {
    const text = await api.toolboxClipboard();
    if (text.trim()) pem = text;
  }

  async function save() {
    if (!editing || !canSave) return;
    const { name, replacing } = editing;
    try {
      await api.rsaAddKey(name, pem);
      editing = null;
      pem = "";
      notify(`${replacing ? "已替换" : "已保存"}「${name.trim()}」`);
      await load();
    } catch (e) {
      fail(String(e));
    }
  }

  async function remove(name: string) {
    pendingDelete = null;
    try {
      await api.rsaDeleteKey(name);
      notify(`已删除「${name}」`);
      await load();
    } catch (e) {
      fail(String(e));
    }
  }

  /** 进来的报名字，跳过的报条数——重复导入时「几个没动」比名字更要紧 */
  function summarize(r: RsaImport): string {
    const parts: string[] = [];
    if (r.added.length) parts.push(`新增 ${r.added.length} 个（${r.added.join("、")}）`);
    if (r.updated.length) parts.push(`更新 ${r.updated.length} 个（${r.updated.join("、")}）`);
    if (r.skipped.length) parts.push(`${r.skipped.length} 个已经有了，跳过`);
    if (r.ignored) parts.push(`${r.ignored} 行不像私钥，跳过`);
    return parts.length ? `导入：${parts.join("，")}` : "这个文件里没有可导入的私钥";
  }

  async function importFile() {
    importing = true;
    try {
      const r = await api.rsaImportFile(importPath);
      notify(summarize(r));
      await load();
    } catch (e) {
      fail(String(e));
    } finally {
      importing = false;
    }
  }

  onMount(async () => {
    await load();
    importPath = await api.rsaImportPath();
    keyFile = await api.rsaKeyFile();
  });
</script>

<header>
  <h1>解密</h1>
  <p>在搜索框里粘贴 RSA 密文，会用这里的私钥逐个尝试解密，解出的明文直接显示、回车复制</p>
</header>

<section>
  <h2>私钥{keys.length ? ` · ${keys.length} 把` : ""}</h2>

  <div class="card">
    {#each keys as k (k.name)}
      <div class="row">
        <div class="label">
          <span>{k.name}</span>
          <span class={k.valid ? "hint" : "err"}>
            {k.valid ? `RSA ${k.bits} 位` : "无法解析，解密时会跳过"}
          </span>
        </div>
        {#if pendingDelete === k.name}
          <div class="btns">
            <button class="btn" onclick={() => (pendingDelete = null)}>取消</button>
            <button class="btn danger" onclick={() => remove(k.name)}>确认删除</button>
          </div>
        {:else}
          <div class="btns">
            <button class="btn" onclick={() => startReplace(k.name)}>替换</button>
            <button class="btn plain remove" onclick={() => (pendingDelete = k.name)}>删除</button>
          </div>
        {/if}
      </div>
    {:else}
      <div class="row">
        <div class="label">
          <span>还没有私钥</span>
          <span class="hint">加一把之后，复制到的密文会自动解开；配置文件里有现成的可以直接导入</span>
        </div>
        <button class="btn primary" onclick={startAdd}>添加私钥</button>
      </div>
    {/each}
  </div>

  {#if keys.length && !editing}
    <div class="add">
      <button class="btn" onclick={startAdd}>添加私钥</button>
    </div>
  {/if}

  {#if editing}
    <div class="card editor">
      <label>
        <span>名称</span>
        <input
          class="input"
          bind:this={nameBox}
          bind:value={editing.name}
          disabled={editing.replacing}
          placeholder="给它起个认得出的名字，如：支付网关"
        />
      </label>
      <label class="top">
        <span>私钥</span>
        <textarea
          class="input mono"
          rows="8"
          spellcheck="false"
          bind:value={pem}
          placeholder={editing.replacing
            ? "粘贴新的私钥以替换（原来那把不会显示出来）"
            : "-----BEGIN PRIVATE KEY-----\n…\n-----END PRIVATE KEY-----"}
        ></textarea>
      </label>
      <div class="field">
        <span></span>
        {#if bits != null}
          <span class="ok">RSA {bits} 位 · 可用</span>
        {:else if bits === null}
          <span class="err">解析不了，需要 PKCS#8 或 PKCS#1 的 RSA 私钥</span>
        {:else}
          <span class="hint">标准 PEM（PKCS#8 / PKCS#1）或裸 base64 都认</span>
        {/if}
      </div>
      <div class="editor-btns">
        <button class="btn" onclick={paste}>从剪贴板粘贴</button>
        <span class="spacer"></span>
        <button class="btn" onclick={() => (editing = null)}>取消</button>
        <button class="btn primary" onclick={save} disabled={!canSave}>
          {editing.replacing ? "替换" : "保存"}
        </button>
      </div>
    </div>
  {/if}

  <h2 class="gap">从文件导入</h2>
  <div class="card">
    <div class="row">
      <div class="label">
        <span>配置文件的路径</span>
        <span class="hint">
          每行一条 <code>名字 = 私钥</code>（私钥是裸 base64）。
          值不像私钥的行会跳过，已经存过的也跳过，同一个文件导几遍都不会重复
        </span>
      </div>
      <button class="btn" onclick={importFile} disabled={importing || !importPath.trim()}>
        {importing ? "导入中…" : "导入"}
      </button>
    </div>
    <div class="row sub">
      <input
        class="input mono path"
        bind:value={importPath}
        spellcheck="false"
        placeholder="/Users/…/keys.properties"
      />
    </div>
  </div>

  <p class="note">
    私钥存在 <code>{keyFile}</code>（权限 0600，只有你能读）。
    解密时会按「每把密钥 × OAEP / PKCS#1 v1.5」挨个试
  </p>
</section>

<style>
  .add {
    margin-top: var(--sp-3);
  }

  /* 两段之间留出标题的呼吸空间 */
  .gap {
    margin-top: var(--sp-5);
  }

  .path {
    flex: 1;
    font-size: var(--fs-xs);
  }

  /* 私钥是大段 base64，等宽 + 换行才看得出粘的是不是完整的一段 */
  .editor textarea.mono {
    font-size: var(--fs-xs);
    line-height: 1.5;
    resize: vertical;
    white-space: pre-wrap;
    word-break: break-all;
  }

  .editor .field .hint,
  .editor .field .ok,
  .editor .field .err {
    font-size: var(--fs-sm);
  }
</style>
