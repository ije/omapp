<main class="relative flex flex-col items-center">
  <h1 class="text-5xl font-medium text-[#ff4000] dark:text-[#ff7141]">omapp</h1>
  <p class="mt-2 text-lg text-gray-500 dark:text-zinc-300">A desktop app built with <strong>Svelte</strong>.</p>
  <nav class="links">
    <a href="https://omapp.dev" target="_blank" title="Website">
      <img src={new URL('./assets/globe.svg', import.meta.url).href} alt="Website" />
    </a>
    <a href="https://docs.omapp.dev" target="_blank" title="Docs">
      <img src={new URL('./assets/docs.svg', import.meta.url).href} alt="Docs" />
    </a>
    <a href="https://github.com/ije/omapp" target="_blank" title="GitHub">
      <img src={new URL('./assets/github.svg', import.meta.url).href} alt="GitHub" />
    </a>
  </nav>
</main>
