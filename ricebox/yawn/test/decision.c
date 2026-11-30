#include "../decision.h"

#define CHECK(condition) do { if (!(condition)) return __LINE__; } while (0)

static const struct yawn_observation joint[] = {
  {1, 0}, {3, 0}, {1, 1}, {3, 1},
};

/* Deliberately operate on explicit relation entries, not the production
   intersection/first-set logic. */
static int oracle(const struct yawn_probe *p, size_t count, uint64_t grants) {
  int best = YAWN_NO_MATCH;
  for (size_t i = 0; i < count; ++i) {
    int collision = 0;
    for (unsigned j = 0; j < 4; ++j) {
      if (((p[i].support[0] >> j) & 1) && ((p[i].support[1] >> j) & 1))
        collision = 1;
    }
    if (!collision && ((grants >> i) & 1) &&
        (best < 0 || p[i].cost < p[best].cost))
      best = (int)i;
  }
  return best;
}

int yawn_decision_tests(void) {
  struct yawn_case proof;
  uint64_t state = 0x1af238955U;
  for (int tester = 0; tester < 512; ++tester) {
    struct yawn_probe p[4];
    for (size_t i = 0; i < 4; ++i) {
      p[i].cost = 1 + i / 2; /* deliberately includes ties */
      for (unsigned k = 0; k < 2; ++k) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        p[i].support[k] = (state % 15) + 1;
      }
    }
    CHECK(yawn_prepare(&proof, joint, 4, p, 4));
    for (uint64_t grants = 0; grants < 16; ++grants)
      CHECK(yawn_choose(&proof, grants) == oracle(p, 4, grants));
    for (size_t i = 0; i < 4; ++i) {
      for (size_t j = 0; j < 4; ++j) {
        const int a = (p[i].support[0] >> j) & 1;
        const int b = (p[i].support[1] >> j) & 1;
        const int expected = a && b ? YAWN_AMBIGUOUS : a ? 0 : b ? 1 : YAWN_NO_MATCH;
        CHECK(yawn_decode(&proof, i, &joint[j]) == expected);
      }
    }
  }

  /* Exact joint correlations distinguish cases with identical marginals. */
  const struct yawn_probe twin = {1, {0x9, 0x6}};
  CHECK(yawn_prepare(&proof, joint, 4, &twin, 1));
  CHECK(yawn_choose(&proof, 1) == 0 && yawn_choose(&proof, 0) == YAWN_NO_MATCH);
  CHECK(yawn_first_success(&proof, 0, 0) == 0 && proof.outcomes[0].ticks == 1);
  CHECK(yawn_first_success(&proof, 0, 1) == 1 && proof.outcomes[1].ticks == 3);
  CHECK(yawn_decode(&proof, 0, NULL) == YAWN_NO_MATCH);
  CHECK(yawn_decode(&proof, 0, &joint[0]) == 0);
  CHECK(yawn_decode(&proof, 0, &joint[1]) == 1);
  const struct yawn_observation inconsistent = {4, 0};
  CHECK(yawn_decode(&proof, 0, &inconsistent) == YAWN_NO_MATCH);
  CHECK(yawn_decode(&proof, 1, &joint[0]) == YAWN_BAD_INPUT);
  CHECK(yawn_first_success(&proof, 0, 2) == YAWN_BAD_INPUT);
  CHECK(yawn_choose(&proof, 2) == YAWN_BAD_INPUT);

  /* Changing current permission does not change a case or old evidence. */
  struct yawn_observation elapsed[] = {{16, 0}, {32, 0}};
  struct yawn_probe three[] = {{4, {2, 2}}, {5, {1, 2}}, {6, {1, 2}}};
  CHECK(yawn_prepare(&proof, elapsed, 2, three, 3));
  /* Registration owns its snapshot, not the caller's mutable scratch. */
  elapsed[0].ticks = 17;
  three[1].support[0] = 2;
  const struct yawn_observation historical = {16, 0};
  CHECK(yawn_choose(&proof, 7) == 1 && proof.catalogue[1].cost == 5);
  CHECK(yawn_choose(&proof, 5) == 2 && proof.catalogue[2].cost == 6);
  CHECK(yawn_decode(&proof, 1, &historical) == 0);
  CHECK(yawn_choose(&proof, 1) == YAWN_NO_MATCH);

  struct yawn_observation wide[64];
  struct yawn_probe catalogue[64];
  for (unsigned i = 0; i < 64; ++i) {
    wide[i] = (struct yawn_observation){i, 0};
    catalogue[i] = (struct yawn_probe){i, {1, UINT64_C(1) << 63}};
  }
  CHECK(yawn_prepare(&proof, wide, 64, catalogue, 64));
  CHECK(yawn_choose(&proof, UINT64_C(1) << 63) == 63);
  CHECK(yawn_decode(&proof, 63, &wide[63]) == 1);
  CHECK(yawn_first_success(&proof, 63, 1) == 63);

  const struct yawn_observation dup[] = {{1, 0}, {1, 0}};
  CHECK(!yawn_prepare(&proof, dup, 2, catalogue, 1));
  CHECK(yawn_choose(&proof, 0) == YAWN_BAD_INPUT);
  CHECK(!yawn_prepare(&proof, joint, 65, catalogue, 1));
  CHECK(!yawn_prepare(&proof, joint, 4, catalogue, 65));
  CHECK(!yawn_prepare(&proof, NULL, 4, catalogue, 1));
  CHECK(!yawn_prepare(&proof, joint, 4, NULL, 1));
  CHECK(!yawn_prepare(&proof, joint, 4, catalogue, 1)); /* out-of-case bit */
  const struct yawn_probe wrong[] = {{2, {1, 2}}, {1, {1, 2}}};
  CHECK(!yawn_prepare(&proof, joint, 4, wrong, 2));
  const struct yawn_probe empty = {1, {0, 1}};
  CHECK(!yawn_prepare(&proof, joint, 4, &empty, 1));
  const struct yawn_probe terminal_error = {1, {4, 8}};
  CHECK(yawn_prepare(&proof, joint, 4, &terminal_error, 1));
  CHECK(yawn_first_success(&proof, 0, 0) == YAWN_NO_MATCH);
  CHECK(yawn_prepare(&proof, joint, 4, NULL, 0));
  CHECK(yawn_choose(&proof, 0) == YAWN_NO_MATCH);
  return 0;
}

#ifndef __wasm__
#include <stdio.h>
int main(void) {
  const int failed = yawn_decision_tests();
  if (failed) {
    fprintf(stderr, "decision check failed at line %d\n", failed);
    return 1;
  }
  puts("Yawn decision: independent oracle, joint correlation, grants and frozen evidence passed");
  return 0;
}
#endif
