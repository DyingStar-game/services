/**
 * The Express app: middleware and routes, without the listener (the tests mount it too).
 */
import cors from 'cors';
import express, { type Express } from 'express';
import morgan from 'morgan';

import { env } from './config/env.js';
import { metricsMiddleware } from './lib/metrics.js';
import { serveOpenapi } from './lib/openapi.js';
import { playerAuth, serviceAuth } from './middleware/auth.js';
import { errorHandler } from './middleware/errorHandler.js';
import { languageMiddleware } from './middleware/language.js';
import { adminRoutes } from './routes/admin.routes.js';
import { internalRoutes } from './routes/internal.routes.js';
import { lawsRoutes, meRoutes } from './routes/player.routes.js';
import { publicRoutes } from './routes/public.routes.js';

export function createApp(): Express {
  const app = express();
  app.use(metricsMiddleware);
  app.use(languageMiddleware);
  if (env.nodeEnv !== 'test') app.use(morgan(env.nodeEnv === 'production' ? 'combined' : 'dev'));
  app.use(cors({ origin: env.corsOrigin, credentials: true }));
  app.use(express.json({ limit: '256kb' }));

  app.get('/openapi.yaml', serveOpenapi);
  app.use('/api/internal', serviceAuth, internalRoutes);
  app.use('/api', publicRoutes);
  app.use('/api/laws', playerAuth, lawsRoutes);
  app.use('/api/me', playerAuth, meRoutes);
  app.use('/api/admin', playerAuth, adminRoutes);

  app.use((_req, res) => {
    res.status(404).json({ error: 'NOT_FOUND', message: 'Route not found', status: 404 });
  });
  app.use(errorHandler);
  return app;
}
