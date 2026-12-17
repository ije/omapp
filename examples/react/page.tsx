import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'

function App() {
  return (
    <main className="relative flex flex-col items-center">
      <h1 className="text-5xl font-medium text-[#089ec8] dark:text-[#61dafb]">omapp</h1>
      <p className="mt-2 text-lg text-gray-500 dark:text-zinc-300">A desktop app built with <strong>React</strong>.</p>
      <nav className="links">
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

const root = createRoot(document.getElementById('root')!)
flushSync(() => root.render(<App />))
