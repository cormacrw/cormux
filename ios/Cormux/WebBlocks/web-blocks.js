// The iPhone app's renderer for mermaid and math blocks; see web-blocks.html. Settings follow
// the desktop's MermaidBlock.svelte and render-math.ts: mermaid in strict mode, KaTeX without
// `trust`, so agent text can't produce links, scripts or raw HTML.

let mermaidLoaded = null
let renders = 0

// Mermaid is 5 MB, so it only loads for the first reply that has a diagram.
function loadMermaid() {
  if (!mermaidLoaded) {
    mermaidLoaded = new Promise((resolve, reject) => {
      const script = document.createElement('script')
      script.src = 'mermaid.min.js'
      script.onload = () => resolve(window.mermaid)
      script.onerror = () => {
        mermaidLoaded = null
        reject(new Error('mermaid did not load'))
      }
      document.head.appendChild(script)
    })
  }
  return mermaidLoaded
}

async function drawMermaid(root, source, options) {
  const mermaid = await loadMermaid()
  mermaid.initialize({
    startOnLoad: false,
    securityLevel: 'strict',
    suppressErrorRendering: true,
    theme: options.dark ? 'dark' : 'neutral',
    themeVariables: { background: 'transparent' },
    fontFamily: '-apple-system, system-ui, sans-serif',
    htmlLabels: false,
    flowchart: { htmlLabels: false },
  })
  renders += 1
  const result = await mermaid.render(`cormux-mermaid-${renders}`, source)
  root.className = 'mermaid'
  root.style.width = `${options.width}px`
  root.innerHTML = result.svg
  const svg = root.querySelector('svg')
  if (!svg) throw new Error('no diagram')
  // Mermaid sizes the diagram to its container with a max-width of its natural size.
  svg.style.width = '100%'
}

function drawMath(root, source) {
  root.className = 'math'
  root.style.width = ''
  window.katex.render(source, root, {
    displayMode: true,
    throwOnError: false,
    trust: false,
  })
}

/**
 * Draws one block into #root and says how big it came out, in CSS pixels. `ok` is false when
 * the block couldn't be drawn, and the app then shows its source as code.
 */
window.cormuxRender = async function (kind, source, options) {
  const root = document.getElementById('root')
  root.innerHTML = ''
  document.body.style.background = options.background
  document.body.style.color = options.color
  root.style.fontSize = `${options.fontSize}px`
  try {
    if (kind === 'mermaid') await drawMermaid(root, source, options)
    else drawMath(root, source)
    await document.fonts.ready
    // Let layout settle after the fonts arrive. A page out of sight may get no frames, so
    // this doesn't wait on one for long.
    await new Promise((resolve) => {
      requestAnimationFrame(() => resolve())
      setTimeout(resolve, 60)
    })
    const box = root.getBoundingClientRect()
    return { ok: true, width: Math.ceil(box.width), height: Math.ceil(box.height) }
  } catch (error) {
    root.innerHTML = ''
    return { ok: false, error: String(error && error.message ? error.message : error) }
  }
}
