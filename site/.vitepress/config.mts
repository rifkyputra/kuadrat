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
    ['meta', { property: 'og:type', content: 'website' }],
    ['meta', { property: 'og:image', content: `${origin}social-preview.png` }],
    ['meta', { name: 'twitter:card', content: 'summary_large_image' }],
    ['meta', { name: 'theme-color', content: '#6b16ed' }],
  ],
  transformHead({ pageData }) {
    const path = pageData.relativePath.replace(/\.md$/, '.html').replace(/^index\.html$/, '')
    return [
      ['link', { rel: 'canonical', href: `${origin}${path}` }],
      ['meta', { property: 'og:title', content: `${pageData.title || 'kuadrat'} | kuadrat` }],
      ['meta', { property: 'og:description', content: pageData.description }],
    ]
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
