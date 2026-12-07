struct Odd { char x[3]; };
struct Two { int x,y,z; };
struct Wide { long a,b,c; };
struct Odd odd(struct Odd);
struct Two two(long,long,long,long,long,struct Two,long);
struct Wide wide(long,struct Wide);
int main(void) {
    struct Odd a = {{2,3,4}}; a=odd(a);
    struct Two b={1,2,3}; b=two(1,2,3,4,5,b,6);
    struct Wide (*indirect)(long,struct Wide)=wide;
    struct Wide c={3,5,7}; c=indirect(2,c);
    return !(a.x[0]==2 && a.x[2]==6 && b.x==7 && b.y==8 && b.z==12 && c.a==5 && c.b==5 && c.c==12);
}
