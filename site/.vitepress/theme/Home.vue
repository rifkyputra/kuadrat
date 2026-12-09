<script setup>
import { withBase } from 'vitepress'
</script>

<template>
  <main class="kq-home" aria-labelledby="product-title">
    <section class="kq-intro">
      <div class="kq-copy">
        <p class="kq-release">Open source · Alpha</p>
        <h1 id="product-title">Your app.<br>One host.<br>systemd.</h1>
        <p class="kq-summary">A deploy loop for Podman Quadlet. Build your app, route it with TLS, check its health, and roll back when a deployment fails.</p>
        <div class="kq-actions">
          <a class="kq-button" :href="withBase('/guide/getting-started.html')">Deploy your first app <span aria-hidden="true">↗</span></a>
          <a class="kq-text-link" href="https://github.com/rifkyputra/kuadrat">View on GitHub</a>
        </div>
        <p class="kq-requirements">Linux · Podman 4.4+ · systemd · Caddy for TLS</p>
      </div>
      <figure class="kq-console">
        <div class="kq-window"><span class="kq-signal" aria-hidden="true"></span> The operator console <span class="kq-window-note">On your host</span></div>
        <img class="kq-light" :src="withBase('/console-light.png')" alt="Kuadrat console showing three running applications and their deployment status" width="2560" height="1520" fetchpriority="high">
        <img class="kq-dark" :src="withBase('/console-dark.png')" alt="Kuadrat console showing three running applications and their deployment status" width="2560" height="1520" fetchpriority="high">
        <figcaption>A real console. Apps, deployment history and logs in one place.</figcaption>
      </figure>
    </section>

    <section class="kq-flow" aria-labelledby="flow-title">
      <div class="kq-section-copy">
        <h2 id="flow-title">From checkout to service.</h2>
        <p>Bring a Git checkout, a Containerfile and a small JSON spec. Kuadrat handles the deployment; systemd keeps the workload running.</p>
      </div>
      <div class="kq-command"><span aria-hidden="true">$</span><code>sudo kuadrat deploy hello /srv/hello</code></div>
      <div class="kq-diagram" role="region" aria-label="Deployment stages; scroll horizontally to see the full diagram" tabindex="0">
        <img class="kq-light kq-flow-image" :src="withBase('/deploy-loop-light.svg')" alt="Deploy stages: Detect, Build, Secrets, Apply, Route, Healthcheck, then Done. A failure triggers rollback." loading="lazy">
        <img class="kq-dark kq-flow-image" :src="withBase('/deploy-loop-dark.svg')" alt="Deploy stages: Detect, Build, Secrets, Apply, Route, Healthcheck, then Done. A failure triggers rollback." loading="lazy">
      </div>
      <a class="kq-text-link" :href="withBase('/guide/deployments.html')">Read how deployment and rollback work</a>
    </section>

    <section class="kq-workbench" aria-labelledby="workbench-title">
      <div class="kq-section-copy">
        <h2 id="workbench-title">Keep the tools you know.</h2>
        <p>Containers become native systemd units. Logs stay in journald. Schedules run on systemd timers. Your server stays understandable.</p>
      </div>
      <div class="kq-capabilities">
        <article>
          <h3>Operate from a console or a shell</h3>
          <p>Watch each deployment stage, follow live logs, and start or stop an app without rebuilding it.</p>
          <a :href="withBase('/guide/operations.html')">Daily operations</a>
        </article>
        <article>
          <h3>Give every app a route</h3>
          <p>Caddy handles domains and TLS. Named Podman secrets keep values out of workload specs.</p>
          <a :href="withBase('/guide/deployments.html#route-a-domain')">Routing and readiness</a>
        </article>
        <article>
          <h3>Use the same loop from your tools</h3>
          <p>Trigger deploys with authenticated GitHub or GitLab hooks. Connect an agent through six focused MCP tools.</p>
          <a :href="withBase('/guide/automation.html')">Automation and MCP</a>
        </article>
        <article>
          <h3>Know the boundary</h3>
          <p>One host, one operator credential, alpha software. No promise of zero downtime or automatic data backups.</p>
          <a :href="withBase('/reference/architecture.html#scope')">Scope and tradeoffs</a>
        </article>
      </div>
    </section>

    <section class="kq-start" aria-labelledby="start-title">
      <div>
        <h2 id="start-title">Start with a small service.</h2>
        <p>The guide takes you from installation to a running Python example, then to your own application.</p>
      </div>
      <a class="kq-button" :href="withBase('/guide/getting-started.html')">Open the quickstart <span aria-hidden="true">↗</span></a>
    </section>
  </main>
</template>
