#ifndef RICEBOX_YAWN_INDEX_H
#define RICEBOX_YAWN_INDEX_H

#include <stddef.h>
#include <stdint.h>

enum yawn_op {
  YAWN_LEAF,
  YAWN_SERIES,
  YAWN_ALL,
};

/* Postorder, dense node IDs. The final node is the endpoint. */
struct yawn_node {
  uint64_t duration;
  uint32_t left;
  uint32_t right;
  uint32_t op;
};

/*
 * Index a read-once binary tree, without allocation. nodes, caps and
 * parented designate disjoint arrays of count elements; endpoint is separate.
 * On success, the endpoint and caps for leaf IDs are valid. On malformed
 * topology or overflow, returns 0; all caps must then be discarded.
 */
int yawn_index(const struct yawn_node *nodes, size_t count, uint64_t *caps,
               uint8_t *parented, uint64_t *endpoint);

/*
 * A trusted query: credit must address a leaf cell in this immutable index.
 * Requests beyond the leaf duration saturate at full removal. No model,
 * safety, request identity or bounds checking is implied by this function.
 */
uint64_t yawn_gain(const uint64_t *credit, uint64_t requested);

#endif
