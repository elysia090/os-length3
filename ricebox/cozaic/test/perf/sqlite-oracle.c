#include "sqlite3.h"
#include <math.h>
#include <stdio.h>
#include <string.h>

static int failures;
static void check(int yes, const char *label, sqlite3 *db){
    if(yes)return;
    ++failures;
    fprintf(stderr,"%s: %s\n",label,db?sqlite3_errmsg(db):"(no handle)");
}
static void sql(sqlite3 *db,const char *text){
    check(sqlite3_exec(db,text,0,0,0)==SQLITE_OK,text,db);
}
static void query(sqlite3 *db,const char *text,const char *expected){
    sqlite3_stmt *q=0;
    int rc=sqlite3_prepare_v2(db,text,-1,&q,0);
    check(rc==SQLITE_OK,"prepare query",db);
    if(rc==SQLITE_OK){
        rc=sqlite3_step(q);
        check(rc==SQLITE_ROW,"query yielded a row",db);
        if(rc==SQLITE_ROW){
            const char *got=(const char *)sqlite3_column_text(q,0);
            check(got&&strcmp(got,expected)==0,text,db);
            if(got)puts(got);
        }
        check(sqlite3_step(q)==SQLITE_DONE,"single result",db);
    }
    sqlite3_finalize(q);
}
int main(int argc,char **argv){
    if(argc!=2)return 100;
    sqlite3 *db=0,*reader=0;
    check(sqlite3_open(argv[1],&db)==SQLITE_OK,"open writer",db);
    if(failures)return 1;
    check(strcmp(sqlite3_libversion(),"3.54.1")==0,"version",db);
    query(db,"PRAGMA journal_mode=WAL","wal");
    sql(db,"CREATE TABLE t(id INTEGER PRIMARY KEY, val TEXT NOT NULL UNIQUE, realval REAL NOT NULL, blobval BLOB NOT NULL);"
           "CREATE TABLE tr(v TEXT NOT NULL);"
           "CREATE INDEX tr_v ON tr(v);"
           "CREATE TRIGGER t_ai AFTER INSERT ON t BEGIN INSERT INTO tr VALUES(new.val); END;"
           "BEGIN IMMEDIATE;");
    sqlite3_stmt *insert=0;
    int rc=sqlite3_prepare_v2(db,"INSERT INTO t VALUES(?1,?2,?3,?4)",-1,&insert,0);
    check(rc==SQLITE_OK,"prepared INSERT",db);
    if(rc==SQLITE_OK){
        for(int i=1;i<=96;i++){
            char val[24]; unsigned char bytes[4]={0,(unsigned char)i,0xff,0x11};
            check(sqlite3_snprintf(sizeof val,val,"row-%03d",i)==val,"variadic string result",db);
            check(sqlite3_bind_int64(insert,1,-((sqlite3_int64)i<<32))==SQLITE_OK,"wide integer bind",db);
            check(sqlite3_bind_text(insert,2,val,-1,SQLITE_TRANSIENT)==SQLITE_OK,"transient text bind",db);
            check(sqlite3_bind_double(insert,3,i*0.125-20)==SQLITE_OK,"double bind",db);
            check(sqlite3_bind_blob(insert,4,bytes,sizeof bytes,SQLITE_TRANSIENT)==SQLITE_OK,"binary bind",db);
            check(sqlite3_step(insert)==SQLITE_DONE,"insert step",db);
            check(sqlite3_reset(insert)==SQLITE_OK,"insert reset",db);
        }
    }
    sqlite3_finalize(insert);
    sql(db,"COMMIT;");
    check(sqlite3_open_v2(argv[1],&reader,SQLITE_OPEN_READONLY,0)==SQLITE_OK,"open concurrent reader",reader);
    if(failures)return 2;
    query(reader,"SELECT count(*) || ':' || sum(id) || ':' || printf('%.3f',sum(realval)) FROM t",
          "96:-19997367730176:-1338.000");
    query(reader,"SELECT hex(blobval) || ':' || val FROM t ORDER BY id LIMIT 1","0060FF11:row-096");
    query(reader,"SELECT group_concat(v,'|') FROM (SELECT v FROM tr WHERE v BETWEEN 'row-045' AND 'row-049' ORDER BY v)",
          "row-045|row-046|row-047|row-048|row-049");
    sql(db,"BEGIN IMMEDIATE; DELETE FROM t; ROLLBACK;");
    query(reader,"SELECT count(*) FROM t","96");
    query(reader,"PRAGMA integrity_check","ok");
    check(sqlite3_close(reader)==SQLITE_OK,"close reader",0);
    check(sqlite3_close(db)==SQLITE_OK,"close writer",0);
    check(sqlite3_open_v2(argv[1],&reader,SQLITE_OPEN_READONLY,0)==SQLITE_OK,"reopen database",reader);
    query(reader,"SELECT sum(length(blobval)) || ':' || min(val) || ':' || max(val) FROM t","384:row-001:row-096");
    check(sqlite3_close(reader)==SQLITE_OK,"close reopened handle",0);
    return failures!=0;
}
