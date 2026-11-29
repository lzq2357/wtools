<script lang="ts">
  /**
   * 新建一条手写的收藏，或者改已有的一条：起名字、改正文、开关「模板」。
   *
   * 收藏原本只能从复制过的内容里标星，而且只能按内容找。这里补上另一半：
   * 常用的那几段可以直接写进来，起个名字，按名字就能搜到；
   * 开了模板的，粘贴时把 {date} 这类占位符换成当下的值。
   */
  import { onMount } from "svelte";
  import { api, type ClipItem } from "../lib/api";
  import { fail } from "../lib/feedback.svelte";
  import Sheet from "../lib/Sheet.svelte";
  import { looksLikeJson } from "./menu";

  let {
    item,
    onClose,
    onSaved,
  }: {
    /** 要改的那条；null 表示新建 */
    item: ClipItem | null;
    onClose: () => void;
    onSaved: (id: number) => void;
  } = $props();

  // 弹窗开着的这段时间 item 不会换，这里就是要它打开那一刻的值
  // svelte-ignore state_referenced_locally
  const init = item;
  const isText = init === null || init.kind === "text";

  let name = $state(init?.name ?? "");
  let text = $state("");
  // 手写的多半就是冲着占位符来的，默认开；已有的保持它原来的样子
  let template = $state(init?.template ?? true);
  /** 正文取到了没有。没取到之前不让存，否则会拿空串把原文盖掉 */
  let loaded = $state(init === null || !isText);
  /** 正文太长、取回来的只是开头一截：这种只让改名字，不让改正文 */
  let truncated = $state(false);
  /** 打开时的正文：没动过就不提交正文，「原样点保存」只会改名字和开关 */
  let original = $state("");
  let saving = $state(false);
  let placeholders = $state<[string, string][]>([]);
  let area = $state<HTMLTextAreaElement>();
  let nameBox = $state<HTMLInputElement>();

  onMount(async () => {
    nameBox?.focus();
    api.favPlaceholders().then((p) => (placeholders = p), fail);
    if (init && isText) {
      try {
        const d = await api.clipDetail(init.id);
        text = original = d.text ?? "";
        truncated = d.truncated;
        loaded = true;
      } catch (e) {
        fail(e);
      }
    }
  });

  const canEditText = $derived(isText && loaded && !truncated);

  const canSave = $derived(loaded && !saving && (!isText || truncated || text.trim() !== ""));

  /** 把占位符插到光标处（选中了一段就替换掉） */
  function insert(token: string) {
    const el = area;
    if (!el || !canEditText) return;
    const { selectionStart: a, selectionEnd: b } = el;
    text = text.slice(0, a) + token + text.slice(b);
    template = true;
    // 等 Svelte 把新值写回 textarea 再摆光标，否则会被冲到末尾
    queueMicrotask(() => {
      el.focus();
      el.selectionStart = el.selectionEnd = a + token.length;
    });
  }

  async function save() {
    if (!canSave) return;
    saving = true;
    try {
      // 正文没动就不提交它：只是改个名字，不该走「改正文」那条路
      const body = canEditText && (init === null || text !== original) ? text : null;
      const id = await api.favSave(init?.id ?? null, name, body, isText && template);
      onSaved(id);
      onClose();
    } catch (e) {
      fail(e);
    } finally {
      saving = false;
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (e.key === "Enter" && e.metaKey) {
      e.preventDefault();
      save();
    }
  }
</script>

<Sheet
  title={init === null ? "新建收藏" : "编辑收藏"}
  hint={init !== null && !init.favorite ? "保存后会加入收藏" : undefined}
  width={600}
  {onClose}
>
  {#snippet actions()}
    {#if isText && looksLikeJson("text", text)}
      <!-- 这块面板不会因为开了别的窗口收起，编到一半的内容留着 -->
      <button class="btn sm" onclick={() => api.jsonOpen(text).catch(fail)} title="在 JSON 格式化窗口里打开这段内容；这里的编辑会留着">
        JSON 格式化
      </button>
    {/if}
    <button class="btn sm" onclick={onClose}>取消</button>
    <button class="btn sm primary" onclick={save} disabled={!canSave} title="⌘↩">保存</button>
  {/snippet}

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="form" onkeydown={onKeydown}>
    <label class="field">
      <span class="label">名称</span>
      <input
        class="input"
        bind:this={nameBox}
        bind:value={name}
        placeholder="可不填。起了名字就能按名字搜到，比如「日报开头」"
        spellcheck="false"
        autocomplete="off"
      />
    </label>

    {#if isText}
      <label class="field grow">
        <span class="label">内容</span>
        <textarea
          class="input"
          bind:this={area}
          bind:value={text}
          rows="8"
          disabled={!canEditText}
          placeholder={loaded ? "要粘贴出去的文字" : "读取中…"}
          spellcheck="false"
        ></textarea>
      </label>
      {#if truncated}
        <p class="hint">这条内容太长，这里只取到开头一截，所以只能改名称，正文保持原样</p>
      {/if}

      <div class="tpl">
        <label class="check">
          <input type="checkbox" bind:checked={template} />粘贴时替换占位符
        </label>
        <span class="hint">不勾就原样粘贴，内容里的花括号不会被动</span>
      </div>
      <div class="tokens" class:off={!template}>
        {#each placeholders as [token, desc] (token)}
          <button class="pill" onclick={() => insert(token)} disabled={!canEditText} title="{desc}（点一下插到光标处）">
            {token}
          </button>
        {/each}
      </div>
    {:else}
      <p class="hint">{init?.kind === "image" ? "图片" : "文件"}收藏只能起名字，内容不能在这里改</p>
    {/if}
  </div>
</Sheet>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-height: 0;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
  }

  .field.grow {
    min-height: 0;
  }

  .label {
    font-size: var(--fs-sm);
    color: var(--text-secondary);
  }

  .field > .input {
    width: 100%;
  }

  textarea.input {
    min-height: 120px;
    max-height: 40vh;
    /* 正文要能选能改，全局默认是不可选 */
    user-select: text;
    -webkit-user-select: text;
  }

  .tpl {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
  }

  .tokens {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1h);
  }

  .tokens .pill {
    font-family: var(--font-mono);
  }

  /* 没开模板时这排占位符只是摆着看的，压暗一点；点了会顺手把模板打开 */
  .tokens.off {
    opacity: 0.55;
  }
</style>
