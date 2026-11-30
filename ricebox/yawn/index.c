#include "index.h"

static uint64_t min_u64(uint64_t x, uint64_t y) { return x < y ? x : y; }

static uint64_t margin(uint64_t child, uint64_t sibling) {
  return child > sibling ? child - sibling : 0;
}

int yawn_index(const struct yawn_node *nodes, size_t count, uint64_t *caps,
               uint8_t *parented, uint64_t *endpoint) {
  if (count == 0 || count > UINT32_MAX)
    return 0;

  for (size_t i = 0; i < count; ++i)
    parented[i] = 0;

  size_t children = 0;
  for (size_t i = 0; i < count; ++i) {
    const struct yawn_node *node = &nodes[i];
    if (node->op == YAWN_LEAF) {
      caps[i] = node->duration;
      continue;
    }

    if (node->op != YAWN_SERIES && node->op != YAWN_ALL)
      return 0;
    const uint32_t l = node->left, r = node->right;
    if (l >= i || r >= i || l == r || parented[l] || parented[r])
      return 0;
    parented[l] = parented[r] = 1;
    children += 2;

    const uint64_t x = caps[l], y = caps[r];
    if (node->op == YAWN_SERIES) {
      if (UINT64_MAX - x < y)
        return 0;
      caps[i] = x + y;
    } else {
      caps[i] = x > y ? x : y;
    }
  }
  if (children != count - 1)
    return 0;

  *endpoint = caps[count - 1];
  /* At each step, the node holds a credit cap; its two children still
     hold original durations. This avoids a second uint64_t array. */
  for (size_t i = count; i != 0;) {
    const struct yawn_node *node = &nodes[--i];
    const uint64_t credit = caps[i];
    if (node->op == YAWN_LEAF) {
      caps[i] = min_u64(credit, node->duration);
      continue;
    }

    const uint32_t l = node->left, r = node->right;
    if (node->op == YAWN_SERIES) {
      caps[l] = caps[r] = credit;
    } else {
      const uint64_t x = caps[l], y = caps[r];
      caps[l] = min_u64(credit, margin(x, y));
      caps[r] = min_u64(credit, margin(y, x));
    }
  }
  return 1;
}

uint64_t yawn_gain(const uint64_t *credit, uint64_t requested) {
  return min_u64(*credit, requested);
}
