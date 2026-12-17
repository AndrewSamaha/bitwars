'use client';

import { Logger, ProxyTransport, type Transport } from '@axiomhq/logging';
import { createUseLogger, createWebVitalsComponent } from '@axiomhq/react';

const enableProxyLogging = process.env.NODE_ENV !== 'development';
const noopTransport: Transport = { log: () => undefined, flush: () => undefined };

export const logger = new Logger({
  transports: enableProxyLogging
    ? [new ProxyTransport({ url: 'http://localhost:3000/api/axiom', autoFlush: true })]
    : [noopTransport],
});

const useLogger = createUseLogger(logger);
const WebVitals = createWebVitalsComponent(logger);

export { useLogger, WebVitals };

