<script setup lang="ts">
/**
 * 渲染 unified diff 文本（或未跟踪文件前缀），自绘高亮
 */
import { computed } from "vue";
import type { DiffResult } from "../api";

interface DiffLine {
  kind: "add" | "del" | "ctx" | "hunk" | "meta" | "warn";
  text: string;
  oldNo?: number;
  newNo?: number;
}

const props = defineProps<{ diff: DiffResult | null }>();

const MAX_ROWS = 2000;
const MAX_LINE_UNITS = 4096;
const preview = computed(() => {
  const d = props.diff;
  const rows: DiffLine[] = [];
  let rowsClipped = false;
  let lineClipped = false;
  const source = (d?.untracked ? d.full_content : d?.text) ?? "";
  let oldNo = 0, newNo = 0, oldLeft = 0, newLeft = 0;
  // Scan only the required prefix. split/map would allocate one entry per source line.
  for (let pos = 0; pos < source.length;) {
    const lf = source.indexOf("\n", pos);
    let raw = source.slice(pos, lf < 0 ? source.length : lf);
    pos = lf < 0 ? source.length : lf + 1;
    if (raw.endsWith("\r")) raw = raw.slice(0, -1);
    let row: DiffLine;
    if (d?.untracked) {
      row = { kind: "add", text: raw, newNo: ++newNo };
    } else if (oldLeft > 0 && raw.startsWith("-")) {
      --oldLeft;
      row = { kind: "del", text: raw.slice(1), oldNo: oldNo++ };
    } else if (newLeft > 0 && raw.startsWith("+")) {
      --newLeft;
      row = { kind: "add", text: raw.slice(1), newNo: newNo++ };
    } else if (oldLeft > 0 && newLeft > 0 && raw.startsWith(" ")) {
      --oldLeft; --newLeft;
      row = { kind: "ctx", text: raw.slice(1), oldNo: oldNo++, newNo: newNo++ };
    } else if (raw.startsWith("@@")) {
      const m = raw.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/);
      oldLeft = m ? Number(m[2] ?? 1) : 0;
      newLeft = m ? Number(m[4] ?? 1) : 0;
      if (m) { oldNo = Number(m[1]); newNo = Number(m[3]); }
      row = { kind: "hunk", text: raw };
    } else if (raw.startsWith("index ") || raw.startsWith("--- ") || raw.startsWith("+++ ")) {
      continue;
    } else {
      row = { kind: raw.startsWith("diff --git") ? "meta" : "warn", text: raw };
    }
    if (rows.length === MAX_ROWS) { rowsClipped = true; break; }
    if (row.text.length > MAX_LINE_UNITS) {
      let n = MAX_LINE_UNITS;
      const last = row.text.charCodeAt(n - 1);
      if (last >= 0xd800 && last <= 0xdbff) --n;
      row.text = row.text.slice(0, n) + "…";
      lineClipped = true;
    }
    rows.push(row);
  }
  return { rows, rowsClipped, lineClipped };
});
</script>

<template>
  <div class="diff-viewer">
    <div v-if="diff?.truncated || preview.rowsClipped || preview.lineClipped" class="diff-notice" role="status">
      预览已截断。
      <span v-if="diff?.truncated">仅预览前 256 KiB 范围内的内容。</span>
      <span v-if="preview.rowsClipped">最多显示 {{ MAX_ROWS }} 行。</span>
      <span v-if="preview.lineClipped">长行仅显示前 {{ MAX_LINE_UNITS }} 个 UTF-16 单元。</span>
    </div>
    <div v-if="!preview.rows.length" class="diff-empty">{{ !diff ? "暂无预览" : diff.truncated ? "预览范围内没有可展示行" : diff.untracked ? "空文件" : "无差异" }}</div>
    <div v-else class="diff-body">
      <div
        v-for="(l, i) in preview.rows"
        :key="i"
        class="diff-line"
        :class="'k-' + l.kind"
      >
        <span class="ln">{{ l.oldNo ?? "" }}</span>
        <span class="ln">{{ l.newNo ?? "" }}</span>
        <span class="sign">{{
          l.kind === "add" ? "+" : l.kind === "del" ? "-" : ""
        }}</span>
        <span class="text">{{ l.text }}</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.diff-viewer {
  border: 1px solid var(--n-border-color, #efeff5);
  border-radius: 6px;
  overflow: auto;
  max-height: 100%;
  background: #fff;
  font-family: "Cascadia Code", Consolas, "Courier New", monospace;
  font-size: 12.5px;
  line-height: 1.55;
}
.diff-notice {
  padding: 6px 12px;
  border-bottom: 1px solid var(--n-border-color, #efeff5);
}
.diff-empty {
  padding: 16px;
  color: #999;
  text-align: center;
}
.diff-body {
  min-width: max-content;
}
.diff-line {
  display: flex;
  white-space: pre;
}
.ln {
  width: 44px;
  flex: none;
  text-align: right;
  padding-right: 8px;
  color: #b0b0b8;
  user-select: none;
}
.sign {
  width: 18px;
  flex: none;
  user-select: none;
  color: #888;
}
.text {
  flex: 1;
  padding-right: 12px;
}
.k-add {
  background: #e6ffed;
  .text {
    color: #22863a;
  }
}
.k-del {
  background: #ffeef0;
  .text {
    color: #cb2431;
    text-decoration: line-through;
    text-decoration-color: rgba(203, 36, 49, 0.4);
  }
}
.k-hunk {
  background: #f1f8ff;
  color: #586069;
  padding: 1px 0;
}
.k-meta {
  color: #999;
  background: #fafbfc;
  font-weight: 600;
}
.k-warn {
  color: #999;
}
.dark .diff-viewer {
  background: #18181c;
}
</style>
