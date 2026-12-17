import axiomClient from '@/lib/axiom/axiom';
import { Logger, AxiomJSTransport, type Transport } from '@axiomhq/logging';
import { createAxiomRouteHandler, nextJsFormatters } from '@axiomhq/nextjs';

const axiomToken = process.env.AXIOM_TOKEN?.trim();
const noopTransport: Transport = { log: () => undefined, flush: () => undefined };

export const logger = new Logger({
  transports: axiomToken
    ? [new AxiomJSTransport({ axiom: axiomClient, dataset: process.env.AXIOM_DATASET! })]
    : [noopTransport],
  formatters: nextJsFormatters,
});

export const withAxiom = createAxiomRouteHandler(logger);

