<script setup lang="ts">
/**
 * 渲染 unified diff 文本（或未跟踪文件全文），自绘高亮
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

const lines = computed<DiffLine[]>(() => {
  const d = props.diff;
  if (!d) return [];
  if (d.untracked) {
    const content = d.full_content ?? "";
    const out: DiffLine[] = content
      .split("\n")
      .map((l) => ({ kind: "add" as const, text: l }));
    if (out.length && out[out.length - 1].text === "") out.pop();
    return out;
  }

  const out: DiffLine[] = [];
  let oldNo = 0;
  let newNo = 0;
  for (const raw of d.text.split("\n")) {
    if (
      raw.startsWith("diff --git") ||
      raw.startsWith("index ") ||
      raw.startsWith("--- ") ||
      raw.startsWith("+++ ") ||
      raw.startsWith("\\ No newline")
    ) {
      if (raw.startsWith("diff --git")) {
        out.push({ kind: "meta", text: raw });
      }
      continue;
    }
    if (raw.startsWith("@@")) {
      // @@ -a,b +c,d @@
      const m = raw.match(/@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
      if (m) {
        oldNo = parseInt(m[1], 10);
        newNo = parseInt(m[2], 10);
      }
      out.push({ kind: "hunk", text: raw });
      continue;
    }
    if (raw.startsWith("+")) {
      out.push({ kind: "add", text: raw.slice(1), newNo: newNo++ });
    } else if (raw.startsWith("-")) {
      out.push({ kind: "del", text: raw.slice(1), oldNo: oldNo++ });
    } else if (raw.startsWith(" ")) {
      out.push({ kind: "ctx", text: raw.slice(1), oldNo: oldNo++, newNo: newNo++ });
    } else if (raw === "") {
      // 尾部空行
      if (out.length) out.push({ kind: "ctx", text: "", oldNo: oldNo++, newNo: newNo++ });
    } else {
      out.push({ kind: "warn", text: raw });
    }
  }
  return out;
});

const hasContent = computed(() => lines.value.length > 0);
</script>

<template>
  <div class="diff-viewer">
    <div v-if="!hasContent" class="diff-empty">无差异</div>
    <div v-else class="diff-body">
      <div
        v-for="(l, i) in lines"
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
