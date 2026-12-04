import {serveSystemPrompt, type SystemPromptPort} from './prompt-system-session.ts';

// This source is emitted at the canonical published Worker URL. No alternate
// execution entry or caller-supplied base URL is present in the bundle.
const site = new URL('../../../', globalThis.location.href);
serveSystemPrompt(self as unknown as SystemPromptPort, site);
