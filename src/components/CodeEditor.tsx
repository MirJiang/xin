import { useEffect, useRef } from "react";
import { basicSetup } from "codemirror";
import { Compartment, EditorState, Prec } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { markdown } from "@codemirror/lang-markdown";
import { oneDark } from "@codemirror/theme-one-dark";
import { search, searchKeymap, SearchCursor } from "@codemirror/search";

/**
 * 外部文件用的真编辑器（CodeMirror 6）。
 *
 * 范围：文档类（.txt / .md / 日志这类纯文本）。代码语言不是目标，
 * 所以只给 Markdown 配语法，其余一律当纯文本（要“看代码颜色”还有只读的「高亮」视图）。
 *
 * 和原来的 textarea 版本保持同一套语义：
 * - 受控：`value` 变了才回灌，避免输入时死循环；
 * - `\n` 为唯一换行（文件里的 CRLF 在 `ext_read` 里已经归一，写回时由 eol 状态还原）；
 * - Ctrl/Cmd+S 交给外层保存；只读态与明暗主题都用 Compartment 热切换。
 */
function langFor(fmt: string) {
  return fmt === "md" || fmt === "markdown" ? markdown() : null;
}

/** 跟随 `<html data-theme>`（theme.ts 只落这一个属性） */
function currentDark(): boolean {
  if (typeof document === "undefined") return false;
  return document.documentElement.getAttribute("data-theme") === "dark";
}

export default function CodeEditor({
  value,
  fmt,
  readOnly,
  onChange,
  onSave,
  highlight,
}: {
  value: string;
  fmt: string;
  readOnly: boolean;
  onChange: (next: string) => void;
  onSave: () => void;
  highlight?: { term: string; line?: number | null; nonce: number } | null;
}) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const ro = useRef(new Compartment());
  const themed = useRef(new Compartment());
  const onChangeRef = useRef(onChange);
  const onSaveRef = useRef(onSave);
  onChangeRef.current = onChange;
  onSaveRef.current = onSave;

  useEffect(() => {
    if (!host.current) return;
    const lang = langFor(fmt);
    // CodeMirror 默认面板是英文；界面文案统一交给应用的中文术语。
    const phrases = {
      Find: "查找",
      Replace: "替换为",
      next: "下一处",
      previous: "上一处",
      all: "全部选中",
      "match case": "区分大小写",
      regexp: "正则表达式",
      "by word": "全字匹配",
      replace: "替换",
      "replace all": "全部替换",
      close: "关闭查找",
      go: "跳转",
      "Go to line": "跳到行",
    };
    const v = new EditorView({
      parent: host.current,
      doc: value,
      extensions: [
        basicSetup,
        search({ top: true }),
        EditorState.phrases.of(phrases),
        keymap.of(searchKeymap),
        EditorView.lineWrapping,
        ro.current.of([
          EditorState.readOnly.of(readOnly),
          EditorView.editable.of(!readOnly),
        ]),
        themed.current.of(currentDark() ? oneDark : []),
        Prec.highest(
          keymap.of([
            {
              key: "Mod-s",
              preventDefault: true,
              run: () => {
                onSaveRef.current();
                return true;
              },
            },
          ]),
        ),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) onChangeRef.current(u.state.doc.toString());
        }),
        ...(lang ? [lang] : []),
      ],
    });
    view.current = v;

    // 选项只显示 Aa / .* / ab，悬停时补完整中文说明。
    const labelOptions = () => {
      for (const label of host.current?.querySelectorAll<HTMLLabelElement>(".cm-search label") ?? []) {
        const input = label.querySelector("input");
        if (input?.name === "case") label.title = "区分大小写";
        if (input?.name === "re") label.title = "正则表达式";
        if (input?.name === "word") label.title = "全字匹配";
      }
    };
    labelOptions();

    // 主题切换是改 <html data-theme>，这里跟着重配
    const mo = new MutationObserver(() => {
      v.dispatch({ effects: themed.current.reconfigure(currentDark() ? oneDark : []) });
    });
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    const panelMo = new MutationObserver(labelOptions);
    panelMo.observe(host.current, { childList: true, subtree: true });

    return () => {
      mo.disconnect();
      panelMo.disconnect();
      v.destroy();
      view.current = null;
    };
    // 只在挂载时建一次；换文件由上层用 key 重新挂载
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 外部内容变化（重新载入 / 切换文件）时回灌
  useEffect(() => {
    const v = view.current;
    if (!v) return;
    const cur = v.state.doc.toString();
    if (cur !== value) {
      v.dispatch({ changes: { from: 0, to: cur.length, insert: value } });
    }
  }, [value]);

  // 只读状态热切换
  useEffect(() => {
    view.current?.dispatch({
      effects: ro.current.reconfigure([
        EditorState.readOnly.of(readOnly),
        EditorView.editable.of(!readOnly),
      ]),
    });
  }, [readOnly]);

  // 从全局搜索打开文件：定位到命中行/关键字并选中。
  useEffect(() => {
    const v = view.current;
    if (!v || !highlight?.term) return;
    const doc = v.state.doc;
    let from = 0;
    if (highlight.line && highlight.line > 0) from = doc.line(Math.min(highlight.line, doc.lines)).from;
    const cursor = new SearchCursor(doc, highlight.term, from, from);
    if (cursor.next()) {
      const { from, to } = cursor.value;
      v.dispatch({ selection: { anchor: from, head: to }, effects: EditorView.scrollIntoView(from, { y: "center" }) });
      v.focus();
    }
  }, [highlight]);

  return <div className="ext-cm" ref={host} />;
}
