import { Hono } from "hono";
import { cors } from "hono/cors";

import { metricsMiddleware } from "./lib/metrics";
import { loggerMiddleware } from "./middleware/logger";
import apiRoutes from "./routes/api";

const app = new Hono();

// Middlewares
// First of all: times every request (see lib/metrics.ts; served on its own port).
app.use("*", metricsMiddleware);
app.use("*", loggerMiddleware);
app.use("*", cors());

// Routes API
app.route("/api", apiRoutes);

export default app;
