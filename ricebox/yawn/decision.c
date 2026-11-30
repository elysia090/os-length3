#include "decision.h"

static uint64_t slots(size_t count) {
  return count == YAWN_CASE_LIMIT ? UINT64_MAX : (UINT64_C(1) << count) - 1;
}

static int first(uint64_t bits) {
  return bits ? __builtin_ctzll(bits) : YAWN_NO_MATCH;
}

static int compare(const struct yawn_observation *a, const struct yawn_observation *b) {
  if (a->status != b->status)
    return a->status < b->status ? -1 : 1;
  return (a->ticks > b->ticks) - (a->ticks < b->ticks);
}

int yawn_prepare(struct yawn_case *out, const struct yawn_observation *outcomes,
                 size_t observations, const struct yawn_probe *catalogue,
                 size_t probes) {
  out->observations = out->probes = 0;
  out->separating = 0;
  if (!observations || observations > YAWN_CASE_LIMIT || probes > YAWN_CASE_LIMIT ||
      !outcomes || (probes && !catalogue))
    return 0;
  const uint64_t all = slots(observations);
  for (size_t i = 0; i < observations; ++i) {
    if (i && compare(&outcomes[i - 1], &outcomes[i]) >= 0)
      return 0;
    out->outcomes[i] = outcomes[i];
  }

  uint64_t separating = 0;
  for (size_t i = 0; i < probes; ++i) {
    const struct yawn_probe *p = &catalogue[i];
    const uint64_t a = p->support[0], b = p->support[1];
    if (!a || !b || ((a | b) & ~all) ||
        (i && catalogue[i - 1].cost > p->cost))
      return 0;
    if (!(a & b))
      separating |= UINT64_C(1) << i;
    out->catalogue[i] = *p;
  }
  out->separating = separating;
  out->observations = observations;
  out->probes = probes;
  return 1;
}

int yawn_choose(const struct yawn_case *proof, uint64_t grants) {
  if (!proof->observations || (grants & ~slots(proof->probes)))
    return YAWN_BAD_INPUT;
  return first(proof->separating & grants);
}

int yawn_decode(const struct yawn_case *proof, size_t probe,
                const struct yawn_observation *seen) {
  if (probe >= proof->probes)
    return YAWN_BAD_INPUT;
  if (!seen)
    return YAWN_NO_MATCH;
  size_t lo = 0, hi = proof->observations;
  while (lo < hi) {
    const size_t mid = lo + (hi - lo) / 2;
    const int cmp = compare(seen, &proof->outcomes[mid]);
    if (cmp < 0) {
      hi = mid;
    } else if (cmp > 0) {
      lo = mid + 1;
    } else {
      const uint64_t bit = UINT64_C(1) << mid;
      const int a = (proof->catalogue[probe].support[0] & bit) != 0;
      const int b = (proof->catalogue[probe].support[1] & bit) != 0;
      return a && b ? YAWN_AMBIGUOUS : a ? 0 : b ? 1 : YAWN_NO_MATCH;
    }
  }
  return YAWN_NO_MATCH;
}

int yawn_first_success(const struct yawn_case *proof, size_t probe, unsigned label) {
  if (probe >= proof->probes || label > 1)
    return YAWN_BAD_INPUT;
  const int i = first(proof->catalogue[probe].support[label]);
  return i >= 0 && proof->outcomes[i].status == 0 ? i : YAWN_NO_MATCH;
}
