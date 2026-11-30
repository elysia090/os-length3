#ifndef RICEBOX_YAWN_STOP_H
#define RICEBOX_YAWN_STOP_H

#include <stddef.h>
#include <stdint.h>

enum { YAWN_PLAN_LIMIT = 64 };

/* A pure question returns 1 exactly in these worlds. Costs are additive. */
struct yawn_question {
  uint64_t yes_worlds, cost;
};

/* A fixed, nonnegative score per world. Greater is better. The action must
   be admissible in every world in which its answer policy prescribes it. */
struct yawn_action {
  uint64_t legal_worlds;
  const uint64_t *scores;
};

/* Up to YAWN_PLAN_LIMIT worlds, questions and actions. These are exact
   semantics for the declared worlds, not a model inferred from traces.
   Keep the model and its arrays immutable and alive while plans or receipts
   refer to it. A new model has a new identity, even if it reuses slot names. */
struct yawn_plan_model {
  size_t worlds, questions, actions;
  const struct yawn_question *question;
  const struct yawn_action *action;
};

enum yawn_catalogue {
  YAWN_CATALOGUE_OPEN,   /* admissible future questions/actions not bounded */
  YAWN_CATALOGUE_CLOSED, /* the granted catalogue is the entire universe */
};

struct yawn_plan_scope {
  const struct yawn_plan_model *model;
  uint64_t questions, actions; /* current grant masks */
  uint64_t plan_budget;
  enum yawn_catalogue catalogue;
};

struct yawn_sequence {
  const struct yawn_plan_model *model;
  const uint8_t *slots;
  size_t count;
};

struct yawn_stop_rule {
  uint64_t goal, worthwhile; /* same fixed-point units as the scores */
  uint64_t work_left;        /* budget for more planning, not probe costs */
};

enum yawn_stop_reason {
  YAWN_STOP_INVALID,
  YAWN_STOP_STALE,
  YAWN_STOP_INFEASIBLE,
  YAWN_STOP_GOAL,
  YAWN_STOP_SATURATED,
  YAWN_STOP_BUDGET,
  YAWN_STOP_UNPROVED,
  YAWN_STOP_CONTINUE,
};

struct yawn_stop_receipt {
  struct yawn_plan_scope scope;
  struct yawn_stop_rule rule;
  uint64_t lower, upper, question_cost;
  int has_lower, has_upper;
  uint8_t action_by_world[YAWN_PLAN_LIMIT]; /* execution witness for lower */
};

/* Assess a fresh scope; no prior bound or score is an input. A model change
   invalidates old sequence slots; current grants are always checked anew.
   Only a closed catalogue can certify the upper. Input and output objects
   must not overlap. This function never asks a question or takes an action. */
enum yawn_stop_reason yawn_stop(struct yawn_stop_receipt *out,
                                const struct yawn_plan_scope *live,
                                const struct yawn_sequence *current,
                                struct yawn_stop_rule rule);

#endif
