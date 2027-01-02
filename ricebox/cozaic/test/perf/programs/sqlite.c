#include <stdio.h>
#include <stdlib.h>
#include "sqlite3.h"
static int cb(void *p, int n, char **v, char **k) {
    for (int i = 0; i < n; i++) printf("%s|", v[i] ? v[i] : "NULL");
    puts("");
    return 0;
}
static void q(sqlite3 *d, const char *s) {
    char *e = 0;
    if (sqlite3_exec(d, s, cb, 0, &e)) {
        printf("ERR %s\n", e);
        exit(1);
    }
}
int main(void) {
    sqlite3 *d;
    if (sqlite3_open(":memory:", &d)) return 1;
    q(d, "create table t(a integer primary key,b text,c real);");
    q(d, "with recursive n(i) as (select 1 union all select i+1 from n where i<200000) insert into "
         "t select i,printf('k%07d',(i*7919)%200003),i*0.37 from n;");
    q(d, "create index tb on t(b);");
    q(d,
      "select count(*),sum(a),round(sum(c),3),min(b),max(b) from t where b like 'k01%' or c>5000;");
    q(d, "select substr(b,1,4) k,count(*),avg(c) from t group by k order by 2 desc,1 limit 5;");
    q(d, "update t set c=c*2 where a%3=0;delete from t where a%7=0;");
    q(d, "select count(*),round(total(c),3) from t t1 where exists(select 1 from t t2 where "
         "t2.b=t1.b and t2.a=t1.a);");
    q(d, "pragma integrity_check;");
    sqlite3_close(d);
    return 0;
}
