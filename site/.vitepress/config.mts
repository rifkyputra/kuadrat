import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vitepress'

const origin = 'https://rifkyputra.github.io/kuadrat/'

export default defineConfig({
  title: 'kuadrat',
  description: 'Deploy an app to one Linux host with Podman Quadlet, systemd and Caddy. A deploy loop with health checks, rollback and an operator console.',
  lang: 'en-US',
  base: '/kuadrat/',
  appearance: true,
  head: [
    ['link', { rel: 'icon', type: 'image/svg+xml', href: '/kuadrat/favicon.svg' }],
    ['meta', { name: 'theme-color', content: '#6b16ed' }],
  ],
  // VitePress's generated 404 bypasses transformPageData.
  transformHead({ page }) {
    return page === '404.md'
      ? [['meta', { id: 'kq-not-found', name: 'robots', content: 'noindex, follow' }]]
      : []
  },
  transformPageData(pageData) {
    const head = pageData.frontmatter.head ??= []
    if (pageData.relativePath === '404.md') return

    const path = pageData.relativePath.replace(/\.md$/, '.html').replace(/^index\.html$/, '')
    const url = new URL(path, origin).href
    const title = `${pageData.title} | kuadrat`
    const image = `${origin}social-preview.png`
    const imageAlt = 'Kuadrat: Podman Quadlet deployment daemon for a single Linux host'
    const structuredData = pageData.relativePath === 'index.md'
      ? {
          '@context': 'https://schema.org',
          '@type': 'SoftwareSourceCode',
          name: 'kuadrat',
          description: pageData.description,
          url: origin,
          codeRepository: 'https://github.com/rifkyputra/kuadrat',
          programmingLanguage: 'Rust',
          runtimePlatform: 'Linux with Podman Quadlet and systemd',
          license: 'https://www.apache.org/licenses/LICENSE-2.0',
        }
      : {
          '@context': 'https://schema.org',
          '@type': 'BreadcrumbList',
          itemListElement: [
            { '@type': 'ListItem', position: 1, name: 'kuadrat', item: origin },
            { '@type': 'ListItem', position: 2, name: pageData.title, item: url },
          ],
        }

    head.push(
      ['link', { rel: 'canonical', href: url }],
      ['meta', { property: 'og:type', content: 'website' }],
      ['meta', { property: 'og:site_name', content: 'kuadrat' }],
      ['meta', { property: 'og:locale', content: 'en_US' }],
      ['meta', { property: 'og:url', content: url }],
      ['meta', { property: 'og:title', content: title }],
      ['meta', { property: 'og:description', content: pageData.description }],
      ['meta', { property: 'og:image', content: image }],
      ['meta', { property: 'og:image:width', content: '1280' }],
      ['meta', { property: 'og:image:height', content: '640' }],
      ['meta', { property: 'og:image:alt', content: imageAlt }],
      ['meta', { name: 'twitter:card', content: 'summary_large_image' }],
      ['meta', { name: 'twitter:title', content: title }],
      ['meta', { name: 'twitter:description', content: pageData.description }],
      ['meta', { name: 'twitter:image', content: image }],
      ['meta', { name: 'twitter:image:alt', content: imageAlt }],
      ['script', { type: 'application/ld+json' }, JSON.stringify(structuredData).replace(/</g, '\\u003c')],
    )
  },
  sitemap: { hostname: origin },
  vite: {
    publicDir: fileURLToPath(new URL('../../docs/assets', import.meta.url)),
  },
  themeConfig: {
    logo: { src: '/logo-mark.svg', alt: '' },
    nav: [
      { text: 'Documentation', link: '/guide/getting-started', activeMatch: '/guide/' },
      { text: 'Reference', link: '/reference/configuration', activeMatch: '/reference/' },
      { text: 'GitHub', link: 'https://github.com/rifkyputra/kuadrat' },
    ],
    sidebar: [
      {
        text: 'Guide',
        items: [
          { text: 'Getting started', link: '/guide/getting-started' },
          { text: 'Deployments & routing', link: '/guide/deployments' },
          { text: 'Console & security', link: '/guide/console' },
          { text: 'Day-to-day operations', link: '/guide/operations' },
          { text: 'Automation & MCP', link: '/guide/automation' },
        ],
      },
      {
        text: 'Reference',
        items: [
          { text: 'Workload configuration', link: '/reference/configuration' },
          { text: 'CLI & host paths', link: '/reference/cli' },
          { text: 'Architecture & scope', link: '/reference/architecture' },
        ],
      },
    ],
    search: { provider: 'local' },
    outline: [2, 3],
    editLink: {
      pattern: 'https://github.com/rifkyputra/kuadrat/edit/main/site/:path',
      text: 'Edit this page on GitHub',
    },
    footer: {
      message: 'Open source under Apache-2.0. Built for one Linux host.',
      copyright: 'kuadrat by Rifky Putra',
    },
  },
})
