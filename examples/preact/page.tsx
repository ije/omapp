import { render } from 'preact'
import '@preact/signals'

function App() {
  return (
    <main class="relative flex flex-col items-center">
      <h1 class="text-5xl font-medium text-[#673ab8] dark:text-[#b794ff]">omapp</h1>
      <p class="mt-2 text-lg text-gray-500 dark:text-zinc-300">A desktop app built with <strong>Preact + Signals</strong>.</p>
      <nav class="links">
        <a href="https://omapp.dev" target="_blank" title="Website">
          <img src="/assets/globe.svg" alt="Website" />
        </a>
        <a href="https://docs.omapp.dev" target="_blank" title="Docs">
          <img src="/assets/docs.svg" alt="Docs" />
        </a>
        <a href="https://github.com/ije/omapp" target="_blank" title="GitHub">
          <img src="/assets/github.svg" alt="GitHub" />
        </a>
      </nav>
    </main>
  )
}

render(<App />, document.getElementById('app')!)
