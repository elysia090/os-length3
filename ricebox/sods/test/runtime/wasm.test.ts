// One documented gate loads the complete actual-Wasm acceptance suite.
import './elf.test.ts';
import './engine.test.ts';
import './integer.test.ts';
import './vector.test.ts';
import './vector-countdown.test.ts';
import './reached-countdown.test.ts';
import './linux.test.ts';
import './regions.test.ts';
import './hot-loops.test.mjs';
import './grouped-entry.test.ts';
import './register-loop/newton.test.ts';
import './resident-start.test.ts';
import './direct-empty-catalog.test.mjs';

import './public.test.ts';
import './userspace.test.ts';

import './namespace.test.ts';

import './mapped.test.ts';
import './machine.test.ts';
import './algorithm-io.test.ts';

import './cold.test.ts';

import "./learning.test.ts";

import './source.test.ts';

import './memory-stack.test.ts';
import './stack-boundary.test.ts';

import './dynamic-stack.test.ts';

import './pipe-tty.test.ts';
import './process-descriptors.test.ts';
import './process-credentials.test.ts';
import './process-tty-open.test.ts';
import './access-width.test.ts';

import './copy.test.ts';
import './word-copy.test.ts';
import './word-fold-order.test.ts';

import './process-clock.test.ts';

import './clock-boundary.test.ts';

import './namespace-stat.test.ts';
import './granted-file.test.ts';
import './namespace-boundary.test.ts';

import './transport-boundary.test.ts';

import './cooperative.test.ts';
import './repeated-move/portable.ts';

import './catalog-rank.test.ts';

import './raw-preparation.test.ts';
import './shared-module.test.ts';
