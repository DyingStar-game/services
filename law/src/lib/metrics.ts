/**
 * Prometheus metrics: HTTP request rate, errors and latency per ROUTE, and the Node.js runtime.
 *
 * Served on its own port (METRICS_PORT, default 9464, 0 disables it), never on the API port: the API port is
 * routed to the internet by the ingress, and metrics are not for the internet. The pod is scraped through its
 * `prometheus.io/*` annotations.
 *
 * The `route` label is the route TEMPLATE (`/api/me/wallet`, `/api/corporations/:id`), never the raw URL: a
 * label per URL would be one series per identifier. A request no route handled is `unmatched`.
 */
import http from 'node:http';

import type { NextFunction, Request, Response } from 'express';
import client from '@prometheus-io/client';

const register = new client.Registry();
client.collectDefaultMetrics({ register });

const duration = new client.Histogram({
  name: 'http_server_request_duration_seconds',
  help: 'Duration of HTTP requests handled by the API, by method, route template and status code.',
  labelNames: ['method', 'route', 'status'] as const,
  buckets: [0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1, 2.5, 5, 10],
  registers: [register],
});

const inFlight = new client.Gauge({
  name: 'http_server_requests_in_flight',
  help: 'HTTP requests currently being handled.',
  registers: [register],
});

/** Times every request. Mount it first, so that it sees the whole chain. */
export function metricsMiddleware(req: Request, res: Response, next: NextFunction): void {
  const stop = duration.startTimer();
  inFlight.inc();
  res.once('finish', () => {
    inFlight.dec();
    const matched = req.route?.path;
    const route = typeof matched === 'string' ? `${req.baseUrl}${matched}` : 'unmatched';
    stop({ method: req.method, route, status: res.statusCode });
  });
  res.once('close', () => {
    // A connection dropped before the response finished never emits `finish`.
    if (!res.writableFinished) inFlight.dec();
  });
  next();
}

/** Starts the metrics server (`/metrics` only). A port of 0 turns it off. */
export function startMetricsServer(port = Number(process.env.METRICS_PORT ?? 9464)): void {
  if (!port) return;
  const server = http.createServer((req, res) => {
    if (req.method === 'GET' && req.url === '/metrics') {
      register
        .metrics()
        .then((body) => {
          res.writeHead(200, { 'Content-Type': register.contentType });
          res.end(body);
        })
        .catch(() => {
          res.writeHead(500);
          res.end();
        });
      return;
    }
    res.writeHead(404);
    res.end();
  });
  server.on('error', (err) => console.error(`Metrics server error: ${err.message}`));
  server.listen(port, () => console.log(`Metrics listening on :${port}/metrics`));
}
