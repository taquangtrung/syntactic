<template>
  <div class="app" :class="{ active: isActive }">
    <h1>{{ title.toUpperCase() }}</h1>
    <button v-if="count < 10" @click="count++">Count: {{ count }}</button>
    <p v-else>Done</p>
    <li v-for="item in items" :key="item.id">{{ item.name }}</li>
  </div>
</template>

<script setup lang="ts">
import { ref, computed } from "vue";

const count = ref(0);
const title = "Orbit";
const isActive = computed(() => count.value > 0);
const items = [{ id: 1, name: "one" }];
</script>

<style scoped>
.app {
  color: #333;
  margin: 0 auto;
}
</style>
