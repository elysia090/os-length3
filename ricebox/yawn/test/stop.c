#include "../decision.h"
#include "../index.h"
#include "../stop.h"

#define CHECK(condition) do { if (!(condition)) return __LINE__; } while (0)
#define BIT(i) (UINT64_C(1) << (i))

/* An independent oracle compares whole transcript rows. It never stores or
   incrementally refines the production blocks. */
static int same_row(const struct yawn_plan_model *m, uint64_t seen, size_t x, size_t y) {
  for (size_t q = 0; q < m->questions; ++q)
    if ((seen & BIT(q)) && ((m->question[q].yes_worlds >> x) & 1) !=
                            ((m->question[q].yes_worlds >> y) & 1))
      return 0;
  return 1;
}

static uint64_t direct_policy(const struct yawn_plan_model *m, uint64_t seen,
                              uint64_t grants, uint64_t possible, uint8_t *witness) {
  uint64_t guaranteed = UINT64_MAX;
  for (size_t x = 0; x < m->worlds; ++x) {
    if (!(possible & BIT(x)))
      continue;
    uint64_t best = 0;
    size_t choice = m->actions;
    for (size_t a = 0; a < m->actions; ++a) {
      if (!(grants & BIT(a)))
        continue;
      uint64_t worst = UINT64_MAX;
      int legal = 1;
      for (size_t y = 0; y < m->worlds; ++y) {
        if (!(possible & BIT(y)) || !same_row(m, seen, x, y))
          continue;
        legal &= (m->action[a].legal_worlds & BIT(y)) != 0;
        if (m->action[a].scores[y] < worst)
          worst = m->action[a].scores[y];
      }
      if (legal && (choice == m->actions || worst > best)) {
        best = worst;
        choice = a;
      }
    }
    /* Generated cases keep a known feasible universal fallback. */
    if (choice == m->actions)
      return UINT64_MAX;
    if (best < guaranteed)
      guaranteed = best;
    if (witness)
      witness[x] = (uint8_t)choice;
  }
  return guaranteed;
}

/* Enumerate every admissible first question and child policy, not just the
   proposed order. Ignoring a constant answer is exact at nonnegative cost. */
static uint64_t exhaustive(const struct yawn_plan_model *m, uint64_t possible,
                           uint64_t questions, uint64_t actions, uint64_t budget) {
  uint64_t result = direct_policy(m, 0, actions, possible, NULL);
  for (size_t q = 0; q < m->questions; ++q) {
    if (!(questions & BIT(q)) || m->question[q].cost > budget)
      continue;
    const uint64_t yes = possible & m->question[q].yes_worlds;
    const uint64_t no = possible ^ yes;
    if (!yes || !no)
      continue;
    const uint64_t rest = questions & ~BIT(q), left = budget - m->question[q].cost;
    const uint64_t a = exhaustive(m, yes, rest, actions, left);
    const uint64_t b = exhaustive(m, no, rest, actions, left);
    const uint64_t better = a < b ? a : b;
    if (better > result)
      result = better;
  }
  return result;
}

static uint32_t random_word(uint32_t *state) {
  uint32_t x = *state;
  x ^= x << 13;
  x ^= x >> 17;
  x ^= x << 5;
  return *state = x;
}

static int check_oracle(void) {
  uint32_t state = UINT32_C(0x534f5f03);
  for (size_t trial = 0; trial < 128; ++trial) {
    struct yawn_question q[3];
    struct yawn_action a[4];
    uint64_t score[4][5];
    const size_t worlds = 3 + random_word(&state) % 3;
    const uint64_t all = BIT(worlds) - 1;
    const struct yawn_plan_model m = {worlds, 3, 4, q, a};
    for (size_t i = 0; i < 3; ++i) {
      q[i].yes_worlds = random_word(&state) & all;
      q[i].cost = random_word(&state) % 3;
    }
    for (size_t i = 0; i < 4; ++i) {
      a[i].legal_worlds = i ? random_word(&state) & all : all;
      a[i].scores = score[i];
      for (size_t j = 0; j < worlds; ++j)
        score[i][j] = random_word(&state) % 17;
    }

    const uint64_t ag = (random_word(&state) & 15) | 1;
    for (uint64_t qg = 0; qg < 8; ++qg) {
      for (uint64_t budget = 0; budget < 4; ++budget) {
        uint64_t possible = qg, joint_cost = 0;
        for (size_t i = 0; i < 3; ++i) {
          if (q[i].cost > budget)
            possible &= ~BIT(i);
          if (possible & BIT(i))
            joint_cost += q[i].cost;
        }
        const uint64_t exact = exhaustive(&m, all, qg, ag, budget);
        const uint64_t upper = direct_policy(&m, possible, ag, all, NULL);
        CHECK(exact <= upper);
        CHECK(joint_cost > budget || exact == upper);
        const struct yawn_plan_scope live = {&m, qg, ag, budget, YAWN_CATALOGUE_CLOSED};
        for (uint64_t asked = 0; asked < 8; ++asked) {
          if (asked & ~qg)
            continue;
          struct yawn_stop_receipt got;
          const struct yawn_stop_rule rule = {12, (trial + asked) % 6, trial % 4};
          uint8_t sequence[3], oracle_actions[5];
          size_t count = 0;
          uint64_t cost = 0;
          for (size_t i = 0; i < 3; ++i) {
            const size_t s = trial % 2 ? 2 - i : i;
            if (asked & BIT(s)) {
              sequence[count++] = (uint8_t)s;
              cost += q[s].cost;
            }
          }
          const struct yawn_sequence current = {&m, sequence, count};
          const enum yawn_stop_reason reason = yawn_stop(&got, &live, &current, rule);
          if (cost > budget) {
            CHECK(reason == YAWN_STOP_INFEASIBLE && !got.has_lower && !got.has_upper);
            continue;
          }
          const uint64_t lower = direct_policy(&m, asked, ag, all, oracle_actions);
          CHECK(got.has_lower && got.lower == lower && lower <= exact &&
                got.has_upper && got.upper == upper && got.question_cost == cost);
          for (size_t w = 0; w < worlds; ++w)
            CHECK(got.action_by_world[w] == oracle_actions[w]);
          const enum yawn_stop_reason expected =
              lower >= rule.goal ? YAWN_STOP_GOAL :
              upper - lower < rule.worthwhile ? YAWN_STOP_SATURATED :
              !rule.work_left ? YAWN_STOP_BUDGET : YAWN_STOP_CONTINUE;
          CHECK(reason == expected);
        }
      }
    }
  }
  return 0;
}

/* Yawn plans its own sequence and advice, using its actual fixed-index
   reductions as scores and its registered answer decoder for each question.
   The unknown winning wait can lie in any one of two groups of two. */
static int self_model(uint64_t margin, uint64_t scores[5][4], struct yawn_question questions[2]) {
  const struct yawn_observation answer[] = {{0, 0}, {1, 0}};
  const struct yawn_probe separation = {1, {1, 2}};
  struct yawn_case decision;
  CHECK(yawn_prepare(&decision, answer, 2, &separation, 1));
  CHECK(yawn_choose(&decision, 1) == 0);
  questions[0] = questions[1] = (struct yawn_question){0, decision.catalogue[0].cost};
  for (size_t w = 0; w < 4; ++w) {
    struct yawn_node nodes[] = {
      {64, 0, 0, YAWN_LEAF}, {70, 0, 0, YAWN_LEAF}, {70, 0, 0, YAWN_LEAF},
      {70, 0, 0, YAWN_LEAF}, {70, 0, 0, YAWN_LEAF}, {0, 1, 2, YAWN_ALL},
      {0, 3, 4, YAWN_ALL}, {0, 5, 6, YAWN_ALL}, {0, 0, 7, YAWN_SERIES},
    };
    nodes[w + 1].duration += margin;
    uint64_t caps[9], endpoint;
    uint8_t parented[9];
    CHECK(yawn_index(nodes, 9, caps, parented, &endpoint));
    CHECK(endpoint == 64 + 70 + margin);
    for (size_t a = 0; a < 5; ++a)
      scores[a][w] = yawn_gain(&caps[a], a ? margin : 64);
    for (size_t q = 0; q < 2; ++q) {
      const int label = yawn_decode(&decision, 0, &answer[(w >> (1 - q)) & 1]);
      CHECK(label == 0 || label == 1);
      if (label)
        questions[q].yes_worlds |= BIT(w);
    }
  }
  return 0;
}

static int check_self(void) {
  uint64_t scores[5][4], scores_new[5][4];
  struct yawn_question questions[2], questions_new[2];
  struct yawn_action actions[5], actions_new[5];
  const struct yawn_plan_model m = {4, 2, 5, questions, actions};
  const struct yawn_plan_model revised = {4, 2, 5, questions_new, actions_new};
  CHECK(!self_model(70, scores, questions) && !self_model(80, scores_new, questions_new));
  for (size_t a = 0; a < 5; ++a) {
    actions[a] = (struct yawn_action){15, scores[a]};
    actions_new[a] = (struct yawn_action){15, scores_new[a]};
  }
  struct yawn_plan_scope live = {&m, 3, 31, 2, YAWN_CATALOGUE_CLOSED};
  const struct yawn_stop_rule tenth = {70, 10, 1}, exact = {70, 6, 1};
  const struct yawn_stop_rule out_of_work = {70, 6, 0};
  const struct yawn_sequence empty = {&m, NULL, 0};
  const uint8_t forward[] = {0, 1}, reverse[] = {1, 0};
  struct yawn_stop_receipt r;
  CHECK(yawn_stop(&r, &live, &empty, tenth) == YAWN_STOP_SATURATED &&
        r.lower == 64 && r.upper == 70 && r.has_lower && r.has_upper);
  CHECK(exhaustive(&m, 15, 3, 31, 2) == 70);
  CHECK(yawn_stop(&r, &live, &empty, exact) == YAWN_STOP_CONTINUE);
  for (size_t i = 0; i < 2; ++i) {
    const uint8_t *order = i ? reverse : forward;
    const struct yawn_sequence single = {&m, order, 1}, both = {&m, order, 2};
    CHECK(yawn_stop(&r, &live, &single, exact) == YAWN_STOP_CONTINUE &&
          r.lower == 64 && r.upper == 70 && r.question_cost == 1);
    CHECK(yawn_stop(&r, &live, &both, exact) == YAWN_STOP_GOAL &&
          r.lower == 70 && r.upper == 70 && r.question_cost == 2);
    for (size_t w = 0; w < 4; ++w)
      CHECK(r.action_by_world[w] == w + 1);
  }

  /* The free-information upper need not attain the optimum at a tighter
     per-plan budget. An incomplete catalogue supplies no upper at all. */
  live.plan_budget = 1;
  CHECK(exhaustive(&m, 15, 3, 31, 1) == 64);
  CHECK(yawn_stop(&r, &live, &empty, exact) == YAWN_STOP_CONTINUE && r.upper == 70);
  CHECK(yawn_stop(&r, &live, &empty, out_of_work) == YAWN_STOP_BUDGET && r.has_upper);
  live.catalogue = YAWN_CATALOGUE_OPEN;
  CHECK(yawn_stop(&r, &live, &empty, tenth) == YAWN_STOP_UNPROVED &&
        r.has_lower && r.lower == 64 && !r.has_upper);
  CHECK(yawn_stop(&r, &live, &empty, out_of_work) == YAWN_STOP_BUDGET && !r.has_upper);
  const struct yawn_stop_rule met_without_upper = {64, 10, 0};
  CHECK(yawn_stop(&r, &live, &empty, met_without_upper) == YAWN_STOP_GOAL && !r.has_upper);

  /* Old saturation must not survive an enlarged authority or model.
     With only the ordered threshold question, unsplittable intervals
     [0,1] and [2,3] are tighter than singleton perfect information. */
  live.catalogue = YAWN_CATALOGUE_CLOSED;
  live.plan_budget = 2;
  live.questions = 1;
  CHECK(yawn_stop(&r, &live, &empty, exact) == YAWN_STOP_SATURATED &&
        r.scope.questions == 1 && r.lower == 64 && r.upper == 64);
  live.questions = 3;
  CHECK(yawn_stop(&r, &live, &empty, exact) == YAWN_STOP_CONTINUE &&
        r.scope.questions == 3 && r.lower == 64 && r.upper == 70);
  live.actions = 1;
  CHECK(yawn_stop(&r, &live, &empty, exact) == YAWN_STOP_SATURATED &&
        r.scope.actions == 1 && r.upper == 64);
  live.actions = 31;
  CHECK(yawn_stop(&r, &live, &empty, exact) == YAWN_STOP_CONTINUE &&
        r.scope.actions == 31 && r.upper == 70);

  const struct yawn_sequence both = {&m, forward, 2};
  live.questions = 1;
  CHECK(yawn_stop(&r, &live, &both, exact) == YAWN_STOP_INFEASIBLE &&
        !r.has_lower && !r.has_upper);
  live.questions = 3;
  CHECK(yawn_stop(&r, &live, &empty, tenth) == YAWN_STOP_SATURATED && r.upper == 70);
  live.model = &revised;
  CHECK(yawn_stop(&r, &live, &empty, tenth) == YAWN_STOP_STALE &&
        !r.has_lower && !r.has_upper);
  const struct yawn_sequence rechecked = {&revised, NULL, 0};
  CHECK(yawn_stop(&r, &live, &rechecked, tenth) == YAWN_STOP_CONTINUE &&
        r.scope.model == &revised && r.lower == 64 && r.upper == 80);
  return 0;
}

static int check_boundary(void) {
  struct yawn_question q[64];
  struct yawn_action a[64];
  uint64_t scores[64];
  for (size_t i = 0; i < 64; ++i) {
    q[i] = (struct yawn_question){BIT(i), i == 63 ? UINT64_MAX : 1};
    a[i] = (struct yawn_action){UINT64_MAX, scores};
    scores[i] = i == 63 ? UINT64_MAX : UINT64_MAX - 1;
  }
  const struct yawn_plan_model m = {64, 64, 64, q, a};
  struct yawn_plan_scope live = {&m, UINT64_MAX, BIT(63), UINT64_MAX, YAWN_CATALOGUE_CLOSED};
  const uint8_t sequence[] = {63, 0}, duplicate[] = {63, 63}, outside[] = {64};
  const struct yawn_sequence good = {&m, sequence, 1}, overflow = {&m, sequence, 2};
  const struct yawn_sequence repeated = {&m, duplicate, 2}, unknown = {&m, outside, 1};
  const struct yawn_stop_rule rule = {UINT64_MAX, 1, 1};
  struct yawn_stop_receipt r;
  CHECK(yawn_stop(&r, &live, &good, rule) == YAWN_STOP_SATURATED &&
        r.lower == UINT64_MAX - 1 && r.upper == r.lower &&
        r.question_cost == UINT64_MAX && r.action_by_world[63] == 63);
  CHECK(yawn_stop(&r, &live, &overflow, rule) == YAWN_STOP_INFEASIBLE);
  CHECK(yawn_stop(&r, &live, &repeated, rule) == YAWN_STOP_INVALID);
  CHECK(yawn_stop(&r, &live, &unknown, rule) == YAWN_STOP_INVALID);
  live.actions = 0;
  CHECK(yawn_stop(&r, &live, &good, rule) == YAWN_STOP_INFEASIBLE &&
        !r.has_lower && !r.has_upper);
  return 0;
}

int yawn_stop_tests(void) {
  int failed = check_oracle();
  if (!failed)
    failed = check_self();
  if (!failed)
    failed = check_boundary();
  return failed;
}

#ifndef __wasm__
#include <stdio.h>
int main(void) {
  const int failed = yawn_stop_tests();
  if (failed) {
    fprintf(stderr, "stopping check failed at line %d\n", failed);
    return 1;
  }
  puts("Yawn stopping: self-planning 6.4 <= best <= 7.0, threshold 1.0; joint probes attain 7.0");
  puts("Yawn stopping: 13,824 candidate/independent-oracle checks, boundaries and stale scopes passed");
  return 0;
}
#endif
