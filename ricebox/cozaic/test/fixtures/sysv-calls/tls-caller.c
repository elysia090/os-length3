extern _Thread_local long counter;
long step(long);
int main(void){
    return !(counter==15 && step(5)==30 && counter==22 && step(29)==45 && counter==53);
}
