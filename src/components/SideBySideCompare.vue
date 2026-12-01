<script setup lang="ts">
/**
 * 双栏对比视图（Beyond Compare 风格）：
 * 左栏 = 本地候选全文（各冲突块取本地），右栏 = 传入候选全文（各冲突块取传入），
 * 两栏按行对齐；每个冲突块上方有一条操作栏，直接选择保留哪一侧。
 * 数据（行对齐关系）由后端 build_compare 计算，本组件只做渲染。
 */
import { computed } from "vue";
import type { ConflictBlock, ConflictCompare } from "../api";

const props = defineProps<{
  compare: ConflictCompare;
  blocks: ConflictBlock[];
  /** 冲突块 start_line -> "ours" | "theirs" | "both" */
  choices: Record<number, string>;
}>();
const emit = defineEmits<{ choose: [startLine: number, value: string] }>();

/** 块索引：start_line -> 序号(1-based) + 块信息 */
const blockByStart = computed(() => {
  const m = new Map<number, { index: number; block: ConflictBlock }>();
  props.blocks.forEach((b, i) => m.set(b.start_line, { index: i + 1, block: b }));
  return m;
});

interface RowView {
  key: number;
  /** 所属冲突块 start_line；null = 上下文行 */
  block: number | null;
  /** 是否为该块的首行（用于渲染块头操作栏） */
  isBlockStart: boolean;
  blockIndex: number;
  startLine: number;
  endLine: number;
  oursCount: number;
  theirsCount: number;
  leftNo: number | null;
  rightNo: number | null;
  leftText: string;
  rightText: string;
  choice: string;
}

const rows = computed<RowView[]>(() => {
  const aligned = props.compare?.rows ?? [];
  const local = props.compare?.local ?? [];
  const remote = props.compare?.remote ?? [];
  const out: RowView[] = [];
  for (let i = 0; i < aligned.length; i++) {
    const r = aligned[i];
    const hit = r.block != null ? blockByStart.value.get(r.block) : undefined;
    const prev = i > 0 ? aligned[i - 1] : null;
    out.push({
      key: i,
      block: r.block,
      isBlockStart: r.block != null && prev?.block !== r.block,
      blockIndex: hit?.index ?? 0,
      startLine: hit?.block.start_line ?? 0,
      endLine: hit?.block.end_line ?? 0,
      oursCount: hit?.block.ours.length ?? 0,
      theirsCount: hit?.block.theirs.length ?? 0,
      leftNo: r.local,
      rightNo: r.remote,
      leftText: r.local != null ? local[r.local - 1] ?? "" : "",
      rightText: r.remote != null ? remote[r.remote - 1] ?? "" : "",
      choice: r.block != null ? props.choices[r.block] ?? "ours" : "",
    });
  }
  return out;
});

function onChoose(block: number | null, value: string) {
  if (block == null) return;
  emit("choose", block, value);
}

/** 单元格样式：冲突块内的行按“保留/丢弃/占位”着色 */
function cellClass(row: RowView, side: "left" | "right") {
  const no = side === "left" ? row.leftNo : row.rightNo;
  if (no == null) return "filler";
  if (row.block == null) return "";
  const keep =
    row.choice === "both" ||
    (side === "left" ? row.choice === "ours" : row.choice === "theirs");
  return [
    side === "left" ? "side-ours" : "side-theirs",
    keep ? "kept" : "dropped",
  ];
}
</script>

<template>
  <div class="cmp">
    <div class="cmp-head">
      <div class="cmp-head-cell">
        <span class="dot ours"></span>
        <span>本地 (ours)</span>
        <span class="sub">{{ compare?.local.length ?? 0 }} 行</span>
      </div>
      <div class="cmp-head-cell">
        <span class="dot theirs"></span>
        <span>传入 (theirs)</span>
        <span class="sub">{{ compare?.remote.length ?? 0 }} 行</span>
      </div>
    </div>

    <template v-for="row in rows" :key="row.key">
      <div v-if="row.isBlockStart" class="cmp-bar">
        <span class="bar-title">
          冲突 #{{ row.blockIndex }}
          <span class="bar-sub">
            行 {{ row.startLine }}–{{ row.endLine }} · 本地
            {{ row.oursCount }} 行 / 传入 {{ row.theirsCount }} 行
          </span>
        </span>
        <n-radio-group
          size="small"
          :value="row.choice"
          @update:value="(v: string) => onChoose(row.block, v)"
        >
          <n-radio-button value="ours">取本地</n-radio-button>
          <n-radio-button value="theirs">取传入</n-radio-button>
          <n-radio-button value="both">两者</n-radio-button>
        </n-radio-group>
      </div>

      <div class="cmp-row" :class="{ 'in-block': row.block != null }">
        <div class="cmp-cell" :class="cellClass(row, 'left')">
          <span class="ln">{{ row.leftNo ?? "" }}</span>
          <span v-if="row.leftNo != null" class="tx">{{ row.leftText }}</span>
        </div>
        <div class="cmp-cell" :class="cellClass(row, 'right')">
          <span class="ln">{{ row.rightNo ?? "" }}</span>
          <span v-if="row.rightNo != null" class="tx">{{ row.rightText }}</span>
        </div>
      </div>
    </template>

    <div v-if="rows.length === 0" class="cmp-empty">无对比内容</div>
  </div>
</template>

<style scoped>
.cmp {
  border: 1px solid rgba(128, 128, 128, 0.18);
  border-radius: 6px;
  background: #fff;
  font-family: "Cascadia Code", Consolas, "Courier New", monospace;
  font-size: 12.5px;
  line-height: 1.55;
}
.cmp-head {
  position: sticky;
  top: 0;
  z-index: 2;
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  background: #fafafa;
  border-bottom: 1px solid #ececec;
  border-radius: 6px 6px 0 0;
  font-family: "Segoe UI", "Microsoft YaHei", sans-serif;
  font-size: 12px;
  color: #555;
}
.cmp-head-cell {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  min-width: 0;
}
.cmp-head-cell + .cmp-head-cell {
  border-left: 1px solid #ececec;
}
.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex: none;
}
.dot.ours {
  background: #e5484d;
}
.dot.theirs {
  background: #2f9e44;
}
.sub {
  margin-left: auto;
  color: #999;
}
.cmp-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 4px 10px;
  background: #fff1f2;
  border-top: 1px solid #ffd3d6;
  border-bottom: 1px solid #ffd3d6;
  font-family: "Segoe UI", "Microsoft YaHei", sans-serif;
  font-size: 12px;
  color: #b91c1c;
}
.bar-title {
  display: flex;
  align-items: center;
  gap: 6px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.bar-sub {
  font-weight: 400;
  color: #d08b8b;
}
.cmp-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
}
.cmp-cell {
  display: flex;
  align-items: flex-start;
  min-width: 0;
}
.cmp-cell + .cmp-cell {
  border-left: 1px solid #f0f0f0;
}
.ln {
  flex: none;
  width: 44px;
  padding-right: 8px;
  text-align: right;
  color: #b0b0b8;
  user-select: none;
}
.tx {
  flex: 1;
  min-width: 0;
  padding-right: 10px;
  white-space: pre-wrap;
  word-break: break-all;
}
/* 冲突块：本地偏红、传入偏绿；保留的一侧加深，丢弃的一侧淡化 */
.cmp-cell.side-ours {
  background: #fff5f5;
}
.cmp-cell.side-theirs {
  background: #f4fbf6;
}
.cmp-cell.kept.side-ours {
  background: #ffe0e3;
}
.cmp-cell.kept.side-theirs {
  background: #d9f5e3;
}
.cmp-cell.dropped {
  opacity: 0.45;
}
.cmp-cell.filler {
  background: repeating-linear-gradient(
    135deg,
    #fbfbfc,
    #fbfbfc 5px,
    #f0f0f4 5px,
    #f0f0f4 10px
  );
}
.cmp-empty {
  padding: 16px;
  color: #999;
  text-align: center;
}
</style>
