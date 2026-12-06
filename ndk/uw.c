typedef int (*cb)(void*,void*);
int _Unwind_Backtrace(cb f, void* a){ (void)f;(void)a; return 5; }
unsigned long _Unwind_GetIP(void* c){ (void)c; return 0; }
unsigned long _Unwind_GetIPInfo(void* c, int* b){ (void)c; *b=0; return 0; }
unsigned long _Unwind_GetCFA(void* c){ (void)c; return 0; }
void* _Unwind_FindEnclosingFunction(void* p){ return p; }
