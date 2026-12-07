long global=8;
_Thread_local long counter=15;
_Thread_local long blank;
_Thread_local long *address_of_global=&global;
static _Thread_local const long bias=4;
long step(long n){
    static _Thread_local long prior=3;
    extern _Thread_local long blank;
    long r=counter+prior+bias+*address_of_global+blank;
    prior=n;
    blank=n+1;
    counter+=n+2;
    return r;
}
