import { useState } from "react";
import { BlockNoteView } from "@blocknote/mantine";
import { useCreateBlockNote } from "@blocknote/react";
import "@blocknote/mantine/style.css";
import "@blocknote/core/fonts/inter.css";

/**
 * P0 spike: minimal BlockNote editor inside Tauri 2 WebView2.
 * Verification targets (spec §7):
 *  1. Chinese IME composition inside the editor
 *  2. block editing / drag handle / slash menu
 *  3. idle RAM (measured externally on the process tree)
 */
export default function App() {
  const editor = useCreateBlockNote({
    initialContent: [
      {
        type: "heading",
        props: { level: 1 },
        content: "P0 Spike · 中文输入验证",
      },
      {
        type: "paragraph",
        content:
          "把光标放到这里，用中文输入法打一段话（例如：今天验证拼音组合输入）。",
      },
      {
        type: "checkListItem",
        props: { checked: false },
        content: "待办块：点击左侧复选框",
      },
      {
        type: "checkListItem",
        props: { checked: true },
        content: "已完成的待办",
      },
      {
        type: "bulletListItem",
        content: "无序列表项",
      },
      {
        type: "numberedListItem",
        content: "有序列表项",
      },
      {
        type: "quote",
        content: "引用块：轻量、本地优先、给 AI 用、给人看。",
      },
      {
        type: "codeBlock",
        props: { language: "rust" },
        content: 'fn main() {\n    println!("hello xin");\n}',
      },
      {
        type: "paragraph",
        content: "在空行输入 / 打开斜杠菜单；拖动左侧 ⋮⋮ 手柄排序块。",
      },
    ],
  });
  const [blockCount, setBlockCount] = useState(editor.document.length);

  return (
    <div className="shell">
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark" />
          <span className="brand-name">Xin</span>
          <span className="brand-sub">P0 spike · BlockNote on WebView2</span>
        </div>
        <div className="topbar-meta">
          <span className="pill">{blockCount} 块</span>
        </div>
      </header>
      <main className="panel">
        <BlockNoteView
          editor={editor}
          theme="light"
          onChange={() => setBlockCount(editor.document.length)}
        />
      </main>
    </div>
  );
}