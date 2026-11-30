#ifndef RICEBOX_YAWN_DECISION_H
#define RICEBOX_YAWN_DECISION_H

#include <stddef.h>
#include <stdint.h>

enum { YAWN_CASE_LIMIT = 64 };
enum {
  YAWN_BAD_INPUT = -3,
  YAWN_AMBIGUOUS = -2,
  YAWN_NO_MATCH = -1,
};

/* One joint terminal observation. Status 0 denotes normal success.
   Tick units and what makes evidence comparable are fixed by the caller. */
struct yawn_observation {
  uint64_t ticks;
  uint32_t status;
};

struct yawn_probe {
  uint64_t cost;
  uint64_t support[2]; /* observation slots, separately for each label */
};

/* An in-process, immutable copy of the registered case. Not a wire format.
   Use only after a successful yawn_prepare on disjoint source arrays. */
struct yawn_case {
  size_t observations, probes;
  uint64_t separating;
  struct yawn_observation outcomes[YAWN_CASE_LIMIT];
  struct yawn_probe catalogue[YAWN_CASE_LIMIT];
};

/* Require unique outcomes ordered by (status, ticks), probes ordered by
   (cost, registered slot), and nonempty in-range support for both labels.
   This checks the finite relation, not its correspondence to a program. */
int yawn_prepare(struct yawn_case *out, const struct yawn_observation *outcomes,
                 size_t observations, const struct yawn_probe *catalogue,
                 size_t probes);

/* Return the cheapest currently permitted separating probe slot. Grants
   are fresh input, never cached proof. This does not execute the probe. */
int yawn_choose(const struct yawn_case *proof, uint64_t grants);

/* Interpret an already validated, comparable observation in its original
   registered case, independent of later grants. NULL denotes no evidence. */
int yawn_decode(const struct yawn_case *proof, size_t probe,
                const struct yawn_observation *seen);

/* Smallest listed successful tick value's slot for one probe and label.
   Evidence remains joint: do not optimize a separate time marginal. */
int yawn_first_success(const struct yawn_case *proof, size_t probe, unsigned label);

#endif
