// An immutable, height-balanced name index. A cursor keeps one root even if a
// later filesystem callback changes the live index before getdents copies out.
type Tree = Name | null;
type Name = {readonly key: string; readonly left: Tree; readonly right: Tree; readonly height: number};
const height = (tree: Tree): number => tree?.height ?? 0;
const name = (key: string, left: Tree, right: Tree): Name =>
  ({key, left, right, height: 1 + Math.max(height(left), height(right))});

function balance(key: string, left: Tree, right: Tree): Name {
  if (left && height(left) > height(right) + 1) {
    const l = left.right;
    if (l && height(l) > height(left.left))
      return name(l.key, name(left.key, left.left, l.left), name(key, l.right, right));
    return name(left.key, left.left, name(key, l, right));
  }
  if (right && height(right) > height(left) + 1) {
    const r = right.left;
    if (r && height(r) > height(right.right))
      return name(r.key, name(key, left, r.left), name(right.key, r.right, right.right));
    return name(right.key, name(key, left, r), right.right);
  }
  return name(key, left, right);
}

function ordered(keys: readonly string[], start: number, end: number): Tree {
  if (start >= end) return null;
  const mid = start + Math.floor((end - start) / 2);
  return name(keys[mid], ordered(keys, start, mid), ordered(keys, mid + 1, end));
}

function change(tree: Tree, key: string, put: boolean): Tree {
  if (!tree) return put ? name(key, null, null) : null;
  if (key < tree.key) return balance(tree.key, change(tree.left, key, put), tree.right);
  if (key > tree.key) return balance(tree.key, tree.left, change(tree.right, key, put));
  if (put) return tree;
  if (!tree.left || !tree.right) return tree.left ?? tree.right;
  let min = tree.right;
  while (min.left) min = min.left;
  return balance(min.key, tree.left, change(tree.right, min.key, false));
}

// AVL height is O(log n). Seeking the first name greater than key uses one
// root-to-leaf walk; subsequent in-order traversal visits O(log n + k)
// nodes in total for k emitted names, with no replay of earlier pages.
function* after(root: Tree, key?: string): IterableIterator<string> {
  const next: Name[] = [];
  let tree = root;
  while (tree) {
    if (key !== undefined && tree.key <= key) tree = tree.right;
    else { next.push(tree); tree = tree.left; }
  }
  while (next.length) {
    const row = next.pop()!;
    yield row.key;
    for (tree = row.right; tree; tree = tree.left) next.push(tree);
  }
}

export class DirOrder {
  #root: Tree;
  constructor(keys: string[]) { this.#root = ordered(keys.sort(), 0, keys.length); }
  insert(key: string): void { this.#root = change(this.#root, key, true); }
  remove(key: string): void { this.#root = change(this.#root, key, false); }
  clear(): void { this.#root = null; }
  after(key?: string): IterableIterator<string> { return after(this.#root, key); }
}
