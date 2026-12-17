import { useEffect, useRef } from "react";
import {
  Code,
  Heading1,
  Heading2,
  Italic,
  Link,
  List,
  ListOrdered,
  ListTodo,
  Pilcrow,
  Quote,
  Redo2,
  Strikethrough,
  Undo2,
} from "lucide-react";
import { alertDialog, promptDialog } from "../confirm";
import { domToMdNode, serializeMarkdown } from "../markdownPreview";
import { guardReadonlyHtml } from "./ReadonlyBox";

function escapeHtml(value: string) {
  return value.replace(/[&<>"']/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[char]!);
}

/** 任务清单的勾选框在预览里也要能点；图片不允许被 contenteditable 缩放。 */
function prepareEditable(root: HTMLElement) {
  for (const input of root.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')) {
    input.disabled = false;
    input.removeAttribute("disabled");
    input.contentEditable = "false";
    input.setAttribute("aria-label", input.checked ? "标记为未完成" : "标记为已完成");
  }
  for (const image of root.querySelectorAll<HTMLImageElement>("img")) image.contentEditable = "false";
}

export default function MarkdownPreviewEditor({
  html,
  editable,
  resetKey,
  onChange,
  onSave,
}: {
  html: string;
  editable: boolean;
  resetKey: number;
  onChange: (markdown: string) => void;
  onSave: () => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const editing = useRef(false);
  const rendered = useRef("");
  const seenReset = useRef(resetKey);
  // React 不能接管这里的 innerHTML：编辑过程中回灌会把光标和撤销历史冲掉。
  const initialHtml = useRef(html);

  useEffect(() => {
    const el = root.current;
    if (!el) return;
    // 编辑时不回灌 HTML：每次输入都重绘会把光标和撤销历史冲掉。
    if ((!editable || !editing.current) && rendered.current !== html) {
      el.innerHTML = html;
      rendered.current = html;
      if (editable) prepareEditable(el);
    }
  }, [html, editable]);

  // FilePane 在一次外部重载的 HTML 就绪后推进 resetKey；即使正文仍有焦点，
  // 也必须换成新版本，否则随后一次输入会拿旧 DOM 覆盖刚同步来的新 snap。
  useEffect(() => {
    if (seenReset.current === resetKey) return;
    seenReset.current = resetKey;
    const el = root.current;
    if (!el) return;
    const hadFocus = el.contains(document.activeElement);
    el.innerHTML = html;
    rendered.current = html;
    if (editable) {
      prepareEditable(el);
      if (hadFocus) {
        el.focus();
        const range = document.createRange();
        range.selectNodeContents(el);
        range.collapse(false);
        const selection = window.getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
      }
    }
    // resetKey 与对应 html 由 FilePane 同批提交，这里只响应重载令牌。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [resetKey]);

  useEffect(() => {
    const el = root.current;
    return el ? guardReadonlyHtml(el, { preserveSelection: editable }) : undefined;
  }, [editable]);

  const emit = () => {
    const el = root.current;
    if (!el || !editable) return;
    const nodes = Array.from(el.childNodes).map(domToMdNode).filter(Boolean);
    onChange(serializeMarkdown(nodes as NonNullable<typeof nodes[number]>[]));
  };

  const command = (name: string, value?: string) => {
    const el = root.current;
    if (!el || !editable) return;
    el.focus();
    document.execCommand(name, false, value);
    prepareEditable(el);
    emit();
  };

  const inlineCode = () => {
    const selection = window.getSelection();
    if (!selection || selection.isCollapsed) return;
    command("insertHTML", `<code>${escapeHtml(selection.toString())}</code>`);
  };

  const addLink = async () => {
    const selection = window.getSelection();
    const range = selection?.rangeCount ? selection.getRangeAt(0).cloneRange() : null;
    const selected = selection?.toString() ?? "";
    const url = await promptDialog("链接地址（https://、mailto: 或相对路径）", "https://");
    if (url === null || !range) return;
    const href = url.trim();
    if (!href || /[\s\x00-\x1f\x7f]/.test(href) || /^(?:javascript|data|vbscript):/i.test(href)) {
      await alertDialog("这个链接地址不能用，请换成 https://、mailto: 或相对路径。");
      return;
    }
    const el = root.current;
    if (!el) return;
    el.focus();
    selection?.removeAllRanges();
    selection?.addRange(range);
    if (!selection?.isCollapsed) {
      // createLink 只包链接，不替换选区，原来的粗体/斜体不会丢。
      document.execCommand("createLink", false, href);
      emit();
      return;
    }
    document.execCommand("insertHTML", false, `<a href="${escapeHtml(href)}">${escapeHtml(selected || href)}</a>`);
    emit();
  };

  const toggleTask = () => {
    const el = root.current;
    const selection = window.getSelection();
    if (!el || !selection?.anchorNode) return;
    const item = (selection.anchorNode instanceof Element ? selection.anchorNode : selection.anchorNode.parentElement)?.closest("li");
    if (!item) {
      command("insertUnorderedList");
      return;
    }
    const existing = item.querySelector<HTMLInputElement>(':scope > input[type="checkbox"]');
    el.focus();
    const range = document.createRange();
    if (existing) range.selectNode(existing);
    else {
      range.selectNodeContents(item);
      range.collapse(true);
    }
    selection.removeAllRanges();
    selection.addRange(range);
    // 走 execCommand，勾选标记的增删也能纳入浏览器原生撤销历史。
    document.execCommand(existing ? "delete" : "insertHTML", false, existing ? undefined : '<input type="checkbox" contenteditable="false"> ');
    prepareEditable(el);
    emit();
  };

  const toggleCheckbox = (event: React.MouseEvent<HTMLDivElement>) => {
    if (!editable || !(event.target instanceof Element)) return;
    const checkbox = event.target.closest<HTMLInputElement>('input[type="checkbox"]');
    if (!checkbox) return;
    event.preventDefault();
    const replacement = checkbox.cloneNode(true) as HTMLInputElement;
    // 浏览器在 click 派发前已切换 checked；复制这个新值，preventDefault 只回滚旧节点。
    replacement.checked = checkbox.checked;
    if (replacement.checked) replacement.setAttribute("checked", "");
    else replacement.removeAttribute("checked");
    const range = document.createRange();
    range.selectNode(checkbox);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    // 原生 checkbox 的 checked 属性变化不进撤销历史；换成可撤销的 HTML 替换事务。
    document.execCommand("insertHTML", false, `${replacement.outerHTML} `);
    if (root.current) prepareEditable(root.current);
    emit();
  };

  const tools = [
    { label: "撤销", icon: <Undo2 size={15} />, run: () => command("undo") },
    { label: "重做", icon: <Redo2 size={15} />, run: () => command("redo") },
    { separator: true },
    { label: "正文", icon: <Pilcrow size={15} />, run: () => command("formatBlock", "P") },
    { label: "一级标题", icon: <Heading1 size={15} />, run: () => command("formatBlock", "H1") },
    { label: "二级标题", icon: <Heading2 size={15} />, run: () => command("formatBlock", "H2") },
    { separator: true },
    { label: "粗体", glyph: "B", run: () => command("bold") },
    { label: "斜体", icon: <Italic size={15} />, run: () => command("italic") },
    { label: "删除线", icon: <Strikethrough size={15} />, run: () => command("strikeThrough") },
    { label: "行内代码", icon: <Code size={15} />, run: inlineCode },
    { label: "插入链接", icon: <Link size={15} />, run: () => void addLink() },
    { separator: true },
    { label: "无序列表", icon: <List size={15} />, run: () => command("insertUnorderedList") },
    { label: "有序列表", icon: <ListOrdered size={15} />, run: () => command("insertOrderedList") },
    { label: "任务清单", icon: <ListTodo size={15} />, run: toggleTask },
    { label: "引用", icon: <Quote size={15} />, run: () => command("formatBlock", "BLOCKQUOTE") },
    { label: "代码块", icon: <Code size={15} />, run: () => command("formatBlock", "PRE") },
  ];

  return (
    <div className={"md-edit" + (editable ? " editable" : "")}>
      {editable && (
        <div className="md-toolbar" role="toolbar" aria-label="Markdown 格式">
          {tools.map((tool, index) =>
            "separator" in tool ? (
              <span className="md-tool-sep" key={index} aria-hidden="true" />
            ) : (
              <button
                key={tool.label}
                type="button"
                title={tool.label}
                aria-label={tool.label}
                onMouseDown={(event) => event.preventDefault()}
                onClick={tool.run}
              >
                {"icon" in tool ? tool.icon : <span className="md-tool-glyph">{tool.glyph}</span>}
              </button>
            ),
          )}
        </div>
      )}
      <div className="ext-preview md-preview-scroll">
        <div
          ref={root}
          className="ext-md"
          contentEditable={editable}
          suppressContentEditableWarning
          role={editable ? "textbox" : undefined}
          aria-label={editable ? "Markdown 正文，直接编辑" : undefined}
          aria-multiline={editable || undefined}
          spellCheck={editable}
          onFocus={() => (editing.current = true)}
          onBlur={() => (editing.current = false)}
          onInput={emit}
          onClick={toggleCheckbox}
          onKeyDown={(event) => {
            if (!editable) return;
            if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
              event.preventDefault();
              onSave();
            } else if (event.key === "Tab") {
              event.preventDefault();
              command("insertText", "\t");
            }
          }}
          onPaste={(event) => {
            if (!editable) return;
            event.preventDefault();
            document.execCommand("insertText", false, event.clipboardData.getData("text/plain"));
            emit();
          }}
          onDrop={(event) => {
            if (editable) event.preventDefault();
          }}
          dangerouslySetInnerHTML={{ __html: initialHtml.current }}
        />
      </div>
      {editable && <div className="md-edit-hint">直接点击正文编辑 · Ctrl+S 保存 · 格式不会以源码形式打扰阅读</div>}
    </div>
  );
}
