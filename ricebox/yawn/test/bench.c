#define _POSIX_C_SOURCE 200809L
#include "../index.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

/* Native comparator on the same pre-loaded, validated release input.
   One full evaluation per query, an already-known starting endpoint. */
static uint64_t scan(const struct yawn_node *nodes, size_t count, size_t leaf,
                     uint64_t d, uint64_t *values) {
  for (size_t i = 0; i < count; ++i) {
    const struct yawn_node *n = &nodes[i];
    if (n->op == YAWN_LEAF) {
      values[i] = i != leaf ? n->duration : d >= n->duration ? 0 : n->duration - d;
    } else {
      uint64_t l = values[n->left], r = values[n->right];
      values[i] = n->op == YAWN_SERIES ? l + r : l > r ? l : r;
    }
  }
  return values[count - 1];
}

static uint64_t ns(void) {
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts))
    abort();
  return (uint64_t)ts.tv_sec * UINT64_C(1000000000) + (uint64_t)ts.tv_nsec;
}

static uint32_t random_word(uint32_t *state) {
  *state ^= *state << 13;
  *state ^= *state >> 17;
  *state ^= *state << 5;
  return *state;
}

int main(int argc, char **argv) {
  if (argc != 2) {
    fputs("bench INVENTORY.bin\n", stderr);
    return 2;
  }
  _Static_assert(sizeof(struct yawn_node) == 24, "fixture ABI");
  static const uint16_t endian = 1;
  if (*(const uint8_t *)&endian != 1)
    return 2;
  FILE *f = fopen(argv[1], "rb");
  uint32_t count;
  if (!f || fread(&count, sizeof count, 1, f) != 1 || count == 0 || count > 1000000)
    return 2;
  struct yawn_node *nodes = malloc(count * sizeof *nodes);
  uint64_t *values = malloc(count * sizeof *values);
  uint64_t *caps = malloc(count * sizeof *caps);
  uint8_t *parented = malloc(count);
  size_t *leaf_ids = malloc(count * sizeof *leaf_ids);
  if (!values || !caps || !nodes || !parented || !leaf_ids)
    return 2;
  if (fread(nodes, sizeof *nodes, count, f) != count || fgetc(f) != EOF || ferror(f))
    return 2;
  fclose(f);

  uint64_t endpoint;
  if (!yawn_index(nodes, count, caps, parented, &endpoint))
    return 2;
  const uint64_t baseline = scan(nodes, count, SIZE_MAX, 0, values);
  if (baseline != endpoint)
    abort();
  size_t n_leaves = 0;
  for (size_t i = 0; i < count; ++i)
    if (nodes[i].op == YAWN_LEAF)
      leaf_ids[n_leaves++] = i;

  enum { PAIRS = 9, QUERIES = 4096 };
  size_t leaf[QUERIES];
  uint64_t d[QUERIES], oracle[QUERIES], indexed[QUERIES];
  uint32_t seed = 0x711417dfU;
  /* Half uniform, half from the nonzero-credit population, when it exists. */
  size_t positive = 0;
  for (size_t i = 0; i < n_leaves; ++i)
    if (caps[leaf_ids[i]])
      ++positive;
  if (!positive)
    return 2;
  size_t *positive_ids = malloc(positive * sizeof *positive_ids);
  if (!positive_ids)
    return 2;
  for (size_t i = 0, j = 0; i < n_leaves; ++i)
    if (caps[leaf_ids[i]])
      positive_ids[j++] = leaf_ids[i];
  for (size_t i = 0; i < QUERIES; ++i) {
    const uint32_t word = random_word(&seed);
    leaf[i] = i % 2 ? positive_ids[word % positive] : leaf_ids[word % n_leaves];
    d[i] = 1 + (random_word(&seed) % 128);
  }

  printf("nodes=%" PRIu32 " leaves=%zu with_positive_cap=%zu baseline_blocks=%" PRIu64
         " queries=%d\n", count, n_leaves, positive, baseline, QUERIES);
  puts("sample,order,build_ns,index_query_batch_ns,linear_scan_batch_ns,gain_sum");
  for (size_t pair = 0; pair < PAIRS; ++pair) {
    uint64_t t_build = 0, t_indexed = 0, t_linear = 0;
    for (size_t arm = 0; arm < 2; ++arm) {
      if ((pair + arm) % 2 == 0) {
        uint64_t t = ns();
        if (!yawn_index(nodes, count, caps, parented, &endpoint))
          abort();
        t_build = ns() - t;
        t = ns();
        for (size_t i = 0; i < QUERIES; ++i)
          indexed[i] = yawn_gain(caps + leaf[i], d[i]);
        t_indexed = ns() - t;
      } else {
        const uint64_t t = ns();
        for (size_t i = 0; i < QUERIES; ++i)
          oracle[i] = baseline - scan(nodes, count, leaf[i], d[i], values);
        t_linear = ns() - t;
      }
    }
    if (endpoint != baseline || memcmp(indexed, oracle, sizeof indexed))
      abort();
    uint64_t sum = 0;
    for (size_t i = 0; i < QUERIES; ++i)
      sum += indexed[i];
    printf("%zu,%s,%" PRIu64 ",%" PRIu64 ",%" PRIu64 ",%" PRIu64 "\n",
           pair, pair % 2 ? "scan-first" : "index-first", t_build, t_indexed, t_linear, sum);
  }
  free(positive_ids);
  free(leaf_ids);
  free(parented);
  free(caps);
  free(values);
  free(nodes);
  return 0;
}
