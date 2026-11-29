<script setup lang="ts">
/**
 * 应用根：提供全局 Provider，实际布局在 MainWindow
 */
import { NDialogProvider, NMessageProvider } from "naive-ui";
import MainWindow from "./components/MainWindow.vue";
</script>

<template>
  <n-message-provider>
    <n-dialog-provider>
      <MainWindow />
    </n-dialog-provider>
  </n-message-provider>
</template>
