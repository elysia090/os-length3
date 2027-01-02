// What was said, looked for by its words.
//
//   GET /v1/search?q=…   {posts, messages}
//
// The posts of the boards of one's servers and the messages to and from one that hold every word of q, in any order and
// whatever their case, newest first, twenty of each. Only one's own: it is read by the session's account. A search looks
// as it is typed, so each asks for two letters at least, and answers from the newest down.

import type {Hono} from 'hono';
import {sql, type SQL} from 'drizzle-orm';
import {rows, type Db, type Vars} from '../serve/request.ts';

const MOST = 20;
/** More words than this, or longer, say nothing more of what is looked for. */
const WORDS = 8, LONG = 200;

export function wordsOf(q: string): string[] {
  return [...new Set(q.slice(0, LONG).toLowerCase().split(/\s+/).filter(Boolean))].slice(0, WORDS);
}
const like = (word: string) => `%${word.replace(/[\\%_]/g, (c) => `\\${c}`)}%`;

export function search(d: {db: Db}, v1: Hono<Vars>) {
  v1.get('/search', async (c) => {
    const me = c.get('userId'), words = wordsOf(c.req.query('q') ?? '');
    if (words.join('').length < 2) return c.json({posts: [], messages: []});
    const holds = (body: SQL) => sql.join(words.map((w) => sql`${body} ilike ${like(w)}`), sql` and `);
    const [posts, messages] = await Promise.all([
      rows<{id: string; board: string; name: string; server: string; room: string; by: string; body: string}>(d.db, sql`
        select p.id, b.id as board, b.name, s.id as server, s.name as room, p.by, p.body
        from server_member m
        join server s on s.id = m.server_id and s.gone_at is null
        join board b on b.server_id = s.id and b.gone_at is null
        join board_post p on p.board_id = b.id and p.gone_at is null
        where m.user_id = ${me} and ${holds(sql`p.body`)}
        order by p.id desc limit ${MOST}`),
      rows<{id: string; address: string; mine: boolean; body: string; time: number}>(d.db, sql`
        select m.id, case when m.from_user = ${me} then m.to_address else m.from_address end as address,
          m.from_user = ${me} as mine, m.body, (extract(epoch from m.created_at) * 1000)::float8 as time
        from message m
        where (m.to_user = ${me} or m.from_user = ${me}) and ${holds(sql`m.body`)}
          and not exists (select 1 from contact k where k.user_id = ${me} and k.state = 'blocked'
            and k.peer = case when m.from_user = ${me} then m.to_user else m.from_user end)
        order by m.created_at desc limit ${MOST}`),
    ]);
    return c.json({posts: posts.map((p) => ({...p, at: parseInt(p.id.slice(0, 9), 36)})), messages});
  });
}
