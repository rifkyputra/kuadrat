import type { Theme } from 'vitepress'
import DefaultTheme from 'vitepress/theme'
import './style.css'

export default {
  extends: DefaultTheme,
  enhanceApp({ router }) {
    if (import.meta.env.SSR) return
    // Own the generated 404's robots tag; VitePress manages normal page metadata.
    router.onAfterRouteChange = () => {
      const existing = document.getElementById('kq-not-found')
      if (!router.route.data.isNotFound) {
        existing?.remove()
      } else if (!existing) {
        const robots = document.createElement('meta')
        robots.id = 'kq-not-found'
        robots.name = 'robots'
        robots.content = 'noindex, follow'
        document.head.appendChild(robots)
      }
    }
  },
} satisfies Theme
