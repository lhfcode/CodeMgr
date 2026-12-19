<script setup lang="ts">
/**
 * 全局命令面板：一个输入框同时搜仓库与动作（借鉴 UGit global-search）
 * Ctrl+P / Ctrl+K 唤起
 */
import { computed, nextTick, ref, watch } from "vue";
import { type Project } from "../api";
import { useProjectStore } from "../stores/projects";

interface PaletteItem {
  id: string;
  type: "repo" | "action";
  title: string;
  description: string;
  keywords: string;
  run: () => void;
}

const show = defineModel<boolean>("show", { default: false });

const projectStore = useProjectStore();

const emit = defineEmits<{
  openAdd: [];
  openSettings: [];
  batchUpdate: [];
  refreshAll: [];
  pullProject: [p: Project];
  openProject: [p: Project];
}>();

const query = ref("");
const activeIndex = ref(0);
const inputRef = ref();

/** 模糊匹配：子序列打分（连续命中加分） */
function fuzzyScore(text: string, q: string): number | null {
  const t = text.toLowerCase();
  const s = q.toLowerCase();
  if (!s) return 0;
  let ti = 0;
  let score = 0;
  let streak = 0;
  for (const ch of s) {
    const idx = t.indexOf(ch, ti);
    if (idx === -1) return null;
    streak = idx === ti ? streak + 1 : 1;
    score += 1 + streak * 0.5;
    ti = idx + ch.length;
  }
  return score;
}

const items = computed<PaletteItem[]>(() => {
  const list: PaletteItem[] = [];
  for (const p of projectStore.projects) {
    const name = projectStore.displayName(p);
    list.push({
      id: "repo:" + p.path,
      type: "repo",
      title: name,
      description: p.path,
      keywords: `${name} ${p.name} ${p.path} ${p.group}`,
      run: () => emit("openProject", p),
    });
    list.push({
      id: "pull:" + p.path,
      type: "action",
      title: `更新 ${name}`,
      description: `git pull / svn update — ${p.path}`,
      keywords: `update pull 拉取 更新 ${name} ${p.name}`,
      run: () => emit("pullProject", p),
    });
  }
  const actions: Array<[string, string, string, () => void]> = [
    ["刷新全部仓库状态", "refresh update 全部 更新", "读取所有项目的工作区状态，不拉取代码", () => emit("refreshAll")],
    ["添加项目 / 扫描目录", "add scan 添加 扫描 新建", "手动添加或批量扫描仓库", () => emit("openAdd")],
    ["打开设置", "settings 设置 配置 工具", "工具路径、自动刷新、更新检查", () => emit("openSettings")],
    ["批量更新模式", "batch 批量 多选", "切换到批量模式勾选多个仓库", () => {
      projectStore.batchMode = !projectStore.batchMode;
      if (projectStore.batchMode) emit("batchUpdate");
    }],
  ];
  for (const [title, kw, desc, run] of actions) {
    list.push({
      id: "action:" + title,
      type: "action",
      title,
      description: desc,
      keywords: `${title} ${kw} ${desc}`,
      run,
    });
  }
  return list;
});

const filtered = computed(() => {
  const q = query.value.trim();
  if (!q) return items.value;
  return items.value
    .map((it) => {
      const s1 = fuzzyScore(it.title, q);
      const s2 = fuzzyScore(it.keywords, q);
      if (s1 === null && s2 === null) return null;
      return { it, score: (s1 ?? 0) * 2 + (s2 ?? 0) };
    })
    .filter((x) => x !== null)
    .sort((a, b) => b!.score - a!.score)
    .map((x) => x!.it);
});

watch(query, () => (activeIndex.value = 0));

watch(show, (v) => {
  if (v) {
    query.value = "";
    activeIndex.value = 0;
    nextTick(() => inputRef.value?.focus());
  }
});

function onKeydown(e: KeyboardEvent) {
  if (e.isComposing || e.keyCode === 229 || (e.key === "Enter" && e.repeat)) return;
  if (e.key === "ArrowDown") {
    e.preventDefault();
    activeIndex.value = Math.min(activeIndex.value + 1, filtered.value.length - 1);
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    activeIndex.value = Math.max(activeIndex.value - 1, 0);
  } else if (e.key === "Enter") {
    e.preventDefault();
    const it = filtered.value[activeIndex.value];
    if (it) {
      show.value = false;
      it.run();
    }
  }
}
</script>

<template>
  <n-modal v-model:show="show" transform-origin="center">
    <div class="palette" @keydown="onKeydown">
      <n-input
        ref="inputRef"
        v-model:value="query"
        placeholder="搜索仓库或动作…（↑↓ 选择，Enter 执行，Esc 关闭）"
        :bordered="false"
        size="large"
      />
      <n-divider style="margin: 0" />
      <div class="palette-list">
        <div
          v-for="(it, i) in filtered"
          :key="it.id"
          class="palette-item"
          :class="{ active: i === activeIndex }"
          @mouseenter="activeIndex = i"
          @click="
            show = false;
            it.run();
          "
        >
          <n-tag size="tiny" :bordered="false" round :type="it.type === 'repo' ? 'info' : 'default'">
            {{ it.type === "repo" ? "仓库" : "动作" }}
          </n-tag>
          <span class="pi-title">{{ it.title }}</span>
          <span class="pi-desc">{{ it.description }}</span>
        </div>
        <div v-if="filtered.length === 0" class="palette-empty">无匹配结果</div>
      </div>
    </div>
  </n-modal>
</template>

<style scoped>
.palette {
  width: 640px;
  max-width: 90vw;
  background: #fff;
  border-radius: 10px;
  box-shadow: 0 8px 40px rgba(0, 0, 0, 0.25);
  overflow: hidden;
}
.palette-list {
  max-height: 380px;
  overflow: auto;
  padding: 6px;
}
.palette-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 10px;
  border-radius: 6px;
  cursor: pointer;
  min-width: 0;
}
.palette-item.active {
  background: rgba(0, 120, 212, 0.12);
}
.pi-title {
  font-size: 13.5px;
  flex: none;
}
.pi-desc {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: #999;
  font-size: 12px;
}
.palette-empty {
  padding: 24px;
  text-align: center;
  color: #999;
}
</style>
