/* Diagnostic dyld interposition for VTK B04 probes; not a complete syscall trace. */
#include <ctype.h>
#include <dirent.h>
#include <fcntl.h>
#include <limits.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#define INTERPOSE(replacement, replacee) __attribute__((used)) static struct { const void *a; const void *b; } pair_##replacee __attribute__((section("__DATA,__interpose"))) = { (const void *)(unsigned long)&replacement, (const void *)(unsigned long)&replacee }
static _Atomic unsigned long dir_opens, dir_entries, file_opens, p_opens, q_opens, mesh_opens, q_fread_bytes, p_fread_bytes, numbered_q_opens;
static _Thread_local int in_trace = 0;
static int within(const char *path) { const char *root=getenv("ISOGAZE_TRACE_ROOT"); return root && path && strncmp(path,root,strlen(root))==0 && (path[strlen(root)]=='/' || path[strlen(root)]=='\0'); }
static int resolve_within(const char *path, char *out, size_t out_len) {
    if (!path) return 0;
    if (within(path)) {
        snprintf(out, out_len, "%s", path);
        return 1;
    }
    char resolved[PATH_MAX];
    if (realpath(path, resolved) && within(resolved)) {
        snprintf(out, out_len, "%s", resolved);
        return 1;
    }
    return 0;
}
static int suffix(const char *path,const char *name) { size_t a=strlen(path),b=strlen(name); return a>=b && !strcmp(path+a-b,name); }
static int excluded_field(const char *path) {
    const char *name = strrchr(path, '/');
    if (!name || *++name != 'q') return 0;
    name++;
    while (isdigit((unsigned char)*name)) name++;
    return !*name || !strcmp(name, ".gz");
}
static FILE *trace_fopen(const char *path,const char *mode) {
    if (!in_trace) {
        in_trace = 1;
        char resolved[PATH_MAX];
        if (resolve_within(path, resolved, sizeof(resolved))) {
            file_opens++;
            if(suffix(resolved,"/p") || suffix(resolved,"/p.gz")) p_opens++;
            if(excluded_field(resolved)) { q_opens++; if (!suffix(resolved,"/q") && !suffix(resolved,"/q.gz")) numbered_q_opens++; }
            if(strstr(resolved,"/polyMesh/")) mesh_opens++;
        }
        in_trace = 0;
    }
    return fopen(path,mode);
}
INTERPOSE(trace_fopen,fopen);
static DIR *trace_opendir(const char *path) {
    if (!in_trace) {
        in_trace = 1;
        char resolved[PATH_MAX];
        if (resolve_within(path, resolved, sizeof(resolved))) dir_opens++;
        in_trace = 0;
    }
    return opendir(path);
}
INTERPOSE(trace_opendir,opendir);
static struct dirent *trace_readdir(DIR *dir) {
    struct dirent *entry=readdir(dir); char path[PATH_MAX];
    if(entry && fcntl(dirfd(dir),F_GETPATH,path)==0 && within(path))dir_entries++;
    return entry;
}
INTERPOSE(trace_readdir,readdir);
static size_t trace_fread(void *ptr,size_t size,size_t n,FILE *stream) {
    size_t got=fread(ptr,size,n,stream); char path[PATH_MAX];
    if(got && fcntl(fileno(stream),F_GETPATH,path)==0 && within(path)) {
        if(excluded_field(path)) q_fread_bytes+=got*size;
        if(suffix(path,"/p") || suffix(path,"/p.gz")) p_fread_bytes+=got*size;
    }
    return got;
}
INTERPOSE(trace_fread,fread);
__attribute__((destructor)) static void report(void) {
    fprintf(stderr,"ISOGAZE_TRACE {\"opendir\":%lu,\"readdir_entries\":%lu,\"fopen\":%lu,\"p_fopen\":%lu,\"q_fopen\":%lu,\"numbered_q_fopen\":%lu,\"mesh_fopen\":%lu,\"p_fread_bytes\":%lu,\"q_fread_bytes\":%lu}\n",dir_opens,dir_entries,file_opens,p_opens,q_opens,numbered_q_opens,mesh_opens,p_fread_bytes,q_fread_bytes);
}
static _Atomic unsigned long p_char_bytes, q_char_bytes;
static void trace_character_bytes(FILE *stream,unsigned long count) {
    char path[PATH_MAX];
    if(count && fcntl(fileno(stream),F_GETPATH,path)==0 && within(path)) {
        if(excluded_field(path)) q_char_bytes+=count;
        if(suffix(path,"/p") || suffix(path,"/p.gz")) p_char_bytes+=count;
    }
}
static int trace_fgetc(FILE *stream) { int value=fgetc(stream); if(value!=EOF)trace_character_bytes(stream,1); return value; }
INTERPOSE(trace_fgetc,fgetc);
static char *trace_fgets(char *buf,int size,FILE *stream) { char *result=fgets(buf,size,stream); if(result)trace_character_bytes(stream,strlen(result)); return result; }
INTERPOSE(trace_fgets,fgets);
__attribute__((destructor)) static void report_chars(void) { fprintf(stderr,"ISOGAZE_TRACE_CHARS {\"p_bytes\":%lu,\"q_bytes\":%lu}\n",p_char_bytes,q_char_bytes); }
