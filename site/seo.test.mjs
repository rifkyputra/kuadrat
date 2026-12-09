import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import config from './.vitepress/config.mts'

function headFor(relativePath, title, description) {
  const page = { relativePath, title, description, headers: [], frontmatter: {} }
  config.transformPageData?.(page)
  return [...config.head, ...(page.frontmatter.head ?? [])]
}

const metas = (head, key) => head
  .filter(([tag, attrs]) => tag === 'meta' && (attrs.name === key || attrs.property === key))
  .map(([, attrs]) => attrs.content)
const canonicals = (head) => head
  .filter(([tag, attrs]) => tag === 'link' && attrs.rel === 'canonical')
  .map(([, attrs]) => attrs.href)
const schemas = (head) => head
  .filter(([tag, attrs]) => tag === 'script' && attrs.type === 'application/ld+json')
  .map(([, , text]) => text)

test('each page carries its own canonical and share metadata into client navigation', () => {
  const home = headFor('index.md', 'Deploy containers', 'Deploy on Linux.')
  const guide = headFor('guide/getting-started.md', 'Installation', 'Install Kuadrat.')
  assert.deepEqual(canonicals(home), ['https://rifkyputra.github.io/kuadrat/'])
  assert.deepEqual(canonicals(guide), ['https://rifkyputra.github.io/kuadrat/guide/getting-started.html'])
  assert.deepEqual(metas(home, 'og:title'), ['Deploy containers | kuadrat'])
  assert.deepEqual(metas(guide, 'og:title'), ['Installation | kuadrat'])
  assert.deepEqual(metas(guide, 'og:url'), ['https://rifkyputra.github.io/kuadrat/guide/getting-started.html'])
  assert.deepEqual(metas(guide, 'og:description'), ['Install Kuadrat.'])
  assert.deepEqual(metas(guide, 'twitter:description'), ['Install Kuadrat.'])
  const breadcrumb = JSON.parse(schemas(guide)[0])
  assert.equal(breadcrumb['@type'], 'BreadcrumbList')
  assert.deepEqual(breadcrumb.itemListElement.map(({ position, item }) => [position, item]), [
    [1, 'https://rifkyputra.github.io/kuadrat/'],
    [2, 'https://rifkyputra.github.io/kuadrat/guide/getting-started.html'],
  ])
})

test('the not-found page cannot advertise itself as an indexable content page', () => {
  const head = [...headFor('404.md', '404', 'Not Found'), ...config.transformHead({ page: '404.md' })]
  assert.ok(metas(head, 'robots').some(value => value.split(',').map(part => part.trim()).includes('noindex')))
  assert.deepEqual(canonicals(head), [])
  assert.deepEqual(metas(head, 'og:url'), [])
  assert.deepEqual(metas(head, 'og:title'), [])
  assert.deepEqual(schemas(head), [])
})

test('JSON-LD preserves content without allowing it to close the script element', () => {
  const description = 'Explain </script><script>alert(1)</script> as text.'
  const head = headFor('index.md', 'Kuadrat', description)
  assert.equal(schemas(head).length, 1)
  const [json] = schemas(head)
  assert.doesNotMatch(json, /<\/script/i)
  assert.equal(JSON.parse(json).description, description)
  assert.equal(JSON.parse(json)['@type'], 'SoftwareSourceCode')
})

test('the generated default 404 includes noindex without a canonical URL', () => {
  const head = readFileSync(new URL('./.vitepress/dist/404.html', import.meta.url), 'utf8').split('</head>')[0]
  assert.match(head, /<meta\b(?=[^>]*\bname=["']robots["'])(?=[^>]*\bcontent=["'][^"']*\bnoindex\b)[^>]*>/i)
  assert.doesNotMatch(head, /<link\b[^>]*\brel=["']canonical["']/i)
})
