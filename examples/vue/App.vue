<script setup lang="ts">
const links = [
  { title: 'Website', href: 'https://omapp.dev', icon: '/assets/globe.svg' },
  { title: 'Docs', href: 'https://docs.omapp.dev', icon: '/assets/docs.svg' },
  { title: 'GitHub', href: 'https://github.com/ije/omapp', icon: '/assets/github.svg' },
]
</script>

<template>
  <main class="relative flex flex-col items-center">
    <h1 class="text-5xl font-medium text-[#42b883] dark:text-[#42d392]">omapp</h1>
    <p class="mt-2 text-lg text-gray-500 dark:text-zinc-300">A desktop app built with <strong>Vue</strong>.</p>
    <nav class="links">
      <a v-for="link in links" :key="link.href" :href="link.href" target="_blank" :title="link.title">
        <img :src="link.icon" :alt="link.title" />
      </a>
    </nav>
  </main>
</template>
