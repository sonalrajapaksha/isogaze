/* Diagnostic dyld interposition for VTK B04 probes; not a complete syscall trace. */
#include <dirent.h>
#include <fcntl.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#define INTERPOSE(replacement, replacee) __attribute__((used)) static struct { const void *a; const void *b; } pair_##replacee __attribute__((section("__DATA,__interpose"))) = { (const void *)(unsigned long)&replacement, (const void *)(unsigned long)&replacee }
static _Atomic unsigned long dir_opens, dir_entries, file_opens, p_opens, q_opens, mesh_opens, q_fread_bytes, p_fread_bytes;
static int within(const char *path) { const char *root=getenv("ISOGAZE_TRACE_ROOT"); return root && path && strncmp(path,root,strlen(root))==0 && (path[strlen(root)]=='/' || path[strlen(root)]=='\0'); }
static int suffix(const char *path,const char *name) { size_t a=strlen(path),b=strlen(name); return a>=b && !strcmp(path+a-b,name); }
static FILE *trace_fopen(const char *path,const char *mode) {
    if (within(path)) { file_opens++; if(suffix(path,"/p"))p_opens++; if(suffix(path,"/q"))q_opens++; if(strstr(path,"/polyMesh/"))mesh_opens++; }
    return fopen(path,mode);
}
INTERPOSE(trace_fopen,fopen);
static DIR *trace_opendir(const char *path) { if(within(path))dir_opens++; return opendir(path); }
INTERPOSE(trace_opendir,opendir);
static struct dirent *trace_readdir(DIR *dir) {
    struct dirent *entry=readdir(dir); char path[4096];
    if(entry && fcntl(dirfd(dir),F_GETPATH,path)==0 && within(path))dir_entries++;
    return entry;
}
INTERPOSE(trace_readdir,readdir);
static size_t trace_fread(void *ptr,size_t size,size_t n,FILE *stream) {
    size_t got=fread(ptr,size,n,stream); char path[4096];
    if(got && fcntl(fileno(stream),F_GETPATH,path)==0 && within(path)) {
        if(suffix(path,"/q"))q_fread_bytes+=got*size;
        if(suffix(path,"/p"))p_fread_bytes+=got*size;
    }
    return got;
}
INTERPOSE(trace_fread,fread);
__attribute__((destructor)) static void report(void) {
    fprintf(stderr,"ISOGAZE_TRACE {\"opendir\":%lu,\"readdir_entries\":%lu,\"fopen\":%lu,\"p_fopen\":%lu,\"q_fopen\":%lu,\"mesh_fopen\":%lu,\"p_fread_bytes\":%lu,\"q_fread_bytes\":%lu}\n",dir_opens,dir_entries,file_opens,p_opens,q_opens,mesh_opens,p_fread_bytes,q_fread_bytes);
}
static _Atomic unsigned long p_char_bytes, q_char_bytes;
static void trace_character_bytes(FILE *stream,unsigned long count) {
    char path[4096];
    if(count && fcntl(fileno(stream),F_GETPATH,path)==0 && within(path)) {
        if(suffix(path,"/q"))q_char_bytes+=count;
        if(suffix(path,"/p"))p_char_bytes+=count;
    }
}
static int trace_fgetc(FILE *stream) { int value=fgetc(stream); if(value!=EOF)trace_character_bytes(stream,1); return value; }
INTERPOSE(trace_fgetc,fgetc);
static char *trace_fgets(char *buf,int size,FILE *stream) { char *result=fgets(buf,size,stream); if(result)trace_character_bytes(stream,strlen(result)); return result; }
INTERPOSE(trace_fgets,fgets);
__attribute__((destructor)) static void report_chars(void) { fprintf(stderr,"ISOGAZE_TRACE_CHARS {\"p_bytes\":%lu,\"q_bytes\":%lu}\n",p_char_bytes,q_char_bytes); }
