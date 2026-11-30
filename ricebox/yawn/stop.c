#include "stop.h"

static uint64_t slots(size_t count) {
  return count == YAWN_PLAN_LIMIT ? UINT64_MAX : (UINT64_C(1) << count) - 1;
}

/* Retain just the nonempty indistinguishability blocks, each a world mask.
   Each queried column splits old blocks but never merges them. */
static size_t refine(uint64_t *blocks, size_t count, uint64_t yes_worlds) {
  size_t next = count;
  for (size_t i = 0; i < count; ++i) {
    const uint64_t yes = blocks[i] & yes_worlds, no = blocks[i] & ~yes_worlds;
    if (yes && no) {
      blocks[i] = no;
      blocks[next++] = yes;
    }
  }
  return next;
}

static int guarantee(const struct yawn_plan_model *model, uint64_t actions,
                     const uint64_t *blocks, size_t count,
                     uint64_t *value, uint8_t *witness) {
  uint64_t result = UINT64_MAX;
  for (size_t i = 0; i < count; ++i) {
    const uint64_t block = blocks[i];
    uint64_t best = 0;
    int choice = -1;
    for (uint64_t rest = actions; rest; rest &= rest - 1) {
      const int slot = __builtin_ctzll(rest);
      const struct yawn_action *a = &model->action[slot];
      if (block & ~a->legal_worlds)
        continue;
      uint64_t worst = UINT64_MAX;
      for (uint64_t worlds = block; worlds; worlds &= worlds - 1) {
        const uint64_t score = a->scores[__builtin_ctzll(worlds)];
        if (score < worst)
          worst = score;
        if (choice >= 0 && worst <= best)
          break; /* stable slot order: a tie cannot displace the witness */
      }
      if (choice < 0 || worst > best) {
        best = worst;
        choice = slot;
      }
    }
    if (choice < 0)
      return 0;
    if (best < result)
      result = best;
    if (witness)
      for (uint64_t worlds = block; worlds; worlds &= worlds - 1)
        witness[__builtin_ctzll(worlds)] = (uint8_t)choice;
  }
  *value = result;
  return 1;
}

enum yawn_stop_reason yawn_stop(struct yawn_stop_receipt *out,
                                const struct yawn_plan_scope *live,
                                const struct yawn_sequence *current,
                                struct yawn_stop_rule rule) {
  out->has_lower = out->has_upper = 0;
  if (!live || !current || !live->model)
    return YAWN_STOP_INVALID;
  out->scope = *live;
  out->rule = rule;
  const struct yawn_plan_model *m = live->model;
  if (current->model != m)
    return YAWN_STOP_STALE;
  if (!m->worlds || m->worlds > YAWN_PLAN_LIMIT ||
      m->questions > YAWN_PLAN_LIMIT || !m->actions || m->actions > YAWN_PLAN_LIMIT ||
      (m->questions && !m->question) || !m->action ||
      (live->catalogue != YAWN_CATALOGUE_OPEN && live->catalogue != YAWN_CATALOGUE_CLOSED) ||
      (live->questions & ~slots(m->questions)) || (live->actions & ~slots(m->actions)) ||
      current->count > m->questions || (current->count && !current->slots))
    return YAWN_STOP_INVALID;

  const uint64_t all = slots(m->worlds);
  for (size_t q = 0; q < m->questions; ++q)
    if (m->question[q].yes_worlds & ~all)
      return YAWN_STOP_INVALID;
  for (size_t a = 0; a < m->actions; ++a)
    if (!m->action[a].scores || (m->action[a].legal_worlds & ~all))
      return YAWN_STOP_INVALID;

  uint64_t blocks[YAWN_PLAN_LIMIT];
  blocks[0] = all;
  size_t count = 1;
  uint64_t seen = 0, budget = live->plan_budget;
  for (size_t i = 0; i < current->count; ++i) {
    const size_t slot = current->slots[i];
    if (slot >= m->questions || (seen & (UINT64_C(1) << slot)))
      return YAWN_STOP_INVALID;
    const uint64_t bit = UINT64_C(1) << slot;
    const struct yawn_question *q = &m->question[slot];
    if (!(live->questions & bit) || q->cost > budget)
      return YAWN_STOP_INFEASIBLE;
    seen |= bit;
    budget -= q->cost;
    if (count < m->worlds)
      count = refine(blocks, count, q->yes_worlds);
  }
  if (!guarantee(m, live->actions, blocks, count, &out->lower, out->action_by_world))
    return YAWN_STOP_INFEASIBLE;
  out->has_lower = 1;
  out->question_cost = live->plan_budget - budget;

  if (live->catalogue == YAWN_CATALOGUE_CLOSED) {
    const size_t previous = count;
    for (uint64_t rest = live->questions & ~seen; rest && count < m->worlds; rest &= rest - 1) {
      const struct yawn_question *q = &m->question[__builtin_ctzll(rest)];
      if (q->cost <= live->plan_budget)
        count = refine(blocks, count, q->yes_worlds);
    }
    if (count == previous) {
      out->upper = out->lower;
    } else if (!guarantee(m, live->actions, blocks, count, &out->upper, NULL)) {
      return YAWN_STOP_INVALID; /* a refinement must preserve feasibility */
    }
    out->has_upper = 1;
  }

  if (out->lower >= rule.goal)
    return YAWN_STOP_GOAL;
  if (out->has_upper && out->upper - out->lower < rule.worthwhile)
    return YAWN_STOP_SATURATED;
  if (!rule.work_left)
    return YAWN_STOP_BUDGET;
  if (!out->has_upper)
    return YAWN_STOP_UNPROVED;
  return YAWN_STOP_CONTINUE;
}
