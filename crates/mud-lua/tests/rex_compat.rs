//! Compare these Lua assertions with Lrexlib rex_pcre2 2.9.2.
use mlua::Lua;
use mud_lua::profile::Profile;

fn run(code: &str) {
    let lua = Lua::new();
    let profile = Profile::new("Rex", "/tmp");
    profile.register(&lua).unwrap();
    lua.load(code).exec().unwrap();
}

#[test]
fn named_captures_keep_text_in_both_result_tables() {
    run(r#"
        local rex = require("rex_pcre2")
        local r = rex.new("(?<word>é)(?<empty>)(?<opt>x)?")
        local i,j,t = r:tfind("aé")
        assert(i==2 and j==3 and t[1]=="é" and t[2]=="" and t[3]==false)
        local a,b,e = r:exec("aé")
        assert(a==2 and b==3 and e[1]==2 and e[2]==3 and e[3]==4 and e[4]==3)
        assert(e[5]==false and e[6]==false)
        for _,v in ipairs({t,e}) do
            assert(v.word=="é" and v.empty=="" and v.opt==false)
        end
        assert(r:tfind("abc")==nil and r:exec("abc")==nil)
    "#);
}

#[test]
fn compiled_pattern_metadata_counts_duplicate_entries_and_excludes_group_zero() {
    run(r#"
        local rex = require("rex_pcre2")
        local flags = {tag=true}
        assert(rex.flags(flags)==flags and flags.tag)
        local r = rex.new("(?<dup>a)|(?<dup>b)|(c)", flags.DUPNAMES)
        local info = r:patterninfo()
        assert(info.CAPTURECOUNT==3 and info.NAMECOUNT==2 and info.NAMEENTRYSIZE==6)
        info.NAMECOUNT = 0
        assert(r:fullinfo().NAMECOUNT==2)
        local _,_,first = r:tfind("a")
        local _,_,second = r:exec("b")
        assert(first[1]=="a" and first.dup==false and second.dup=="b")
        local plain = rex.new("abc"):fullinfo()
        assert(plain.CAPTURECOUNT==0 and plain.NAMECOUNT==0 and plain.NAMEENTRYSIZE==0)
    "#);
}

#[test]
fn execution_options_apply_to_methods_and_scanners() {
    run(r#"
        local f = rex.flags()
        assert(not rex.find("a", "^a", 1, 0, f.NOTBOL))
        assert(not rex.new("a$"):match("a",1,f.NOTEOL))
        assert(not rex.find("ab","b",1,f.ANCHORED))
        assert(rex.find("ab","B",2,f.ANCHORED+f.CASELESS)==2)
        assert(rex.count("abc","a*",0,f.NOTEMPTY)==1)
        assert(rex.gsub("ab", "a|b$", "x", nil, 0, f.NOTEOL)=="xb")
        assert(rex.match("a.b","a.b",1,f.LITERAL)=="a.b")
        assert(rex.match("axb","a.b",1,f.LITERAL)==nil)
        assert(not pcall(rex.match,"ab","abc",1,0,f.PARTIAL_SOFT))
        assert(not pcall(rex.new,".",1073741824))
        assert(not pcall(rex.match,"abc",".",1,0,1073741824))
    "#);
}

#[test]
fn dfa_alternatives_truncation_partial_and_workspace_limits() {
    run(r#"
        local f = rex.flags()
        local r = rex.new("(?<x>a)(b?)|a+")
        local a,t,n = r:dfa_exec("zaa")
        assert(a==2 and n==2 and #t==2 and t[1]==3 and t[2]==2)
        a,t,n = r:dfa_exec("zaa",1,f.DFA_SHORTEST)
        assert(a==2 and n==1 and t[1]==2)
        a,t,n = r:dfa_exec("zaa",1,0,2,100)
        assert(a==2 and n==0 and #t==1 and t[1]==3)
        a,t,n = rex.new("abc"):dfa_exec("ab",1,f.PARTIAL_SOFT)
        assert(a==1 and n==-2 and #t==1 and t[1]==2)
        assert(not r:dfa_exec("zzz"))
        assert(not pcall(r.dfa_exec,r,"zaa",1,0,10,9999999))
        assert(not pcall(r.dfa_exec,r,"zaa",1,64))
    "#);
}

#[test]
fn configuration_metadata_and_conditional_substitution() {
    run(r#"
        local c = {tag=true}
        assert(rex.config(c)==c and c.tag and c.PCRE2_CONFIG_UNICODE==1)
        assert(rex.version():find("^10%."))
        local info=rex.new("(?<=abc)(.)%1"):patterninfo()
        assert(info.MAXLOOKBEHIND==3 and info.MINLENGTH==3 and info.SIZE>0)
        assert(info.MATCHEMPTY==0 and rex.new(""):fullinfo().MATCHEMPTY==1)
        local result,n,k = rex.gsub("abcd",".","Q",function(i,j,v)
            assert(i==j and v=="Q")
            if i==1 then return false end
            return "S",1
        end)
        assert(result=="aSQd" and n==3 and k==2)
    "#);
}

#[test]
fn byte_subjects_and_patterns_keep_exact_octets_without_changing_unicode_matches() {
    run(r#"
        local f = rex.flags()
        local r = rex.new("(?<byte>.)")
        local bytes = string.char(255,0,128,191)
        local a,b,t = r:tfind(bytes)
        assert(a==1 and b==1 and t.byte==bytes:sub(1,1))
        local i,j,offsets = r:exec(bytes,-1)
        assert(i==4 and j==4 and offsets[1]==4 and offsets[2]==4 and offsets.byte==bytes:sub(-1))
        assert(rex.count(bytes,r)==4 and rex.count(bytes,"")==5)
        assert(rex.gsub(bytes,r,"%1")==bytes)
        local it=rex.gmatch(bytes,r)
        for n=1,4 do assert(it()==bytes:sub(n,n)) end
        assert(it()==nil)
        assert(rex.match(bytes,bytes)==bytes)
        assert(rex.match(bytes,bytes,1,f.LITERAL)==bytes)
        local start,ends,n=r:dfa_exec(bytes,3)
        assert(start==3 and ends[1]==3 and n==1)
        assert(rex.count("é",r)==1 and rex.match("é",r)=="é")
        assert(rex.count("é",".",f.NEVER_UTF)==2)
        assert(rex.match("é",".",2,f.NEVER_UTF)==string.char(169))
        assert(not pcall(rex.match,bytes,".",1,f.UTF))
        assert(not pcall(rex.match,bytes,"(*UTF)."))
        assert(not pcall(rex.new,bytes,f.UTF))
        assert(not pcall(rex.new,".",f.NEVER_UTF+f.UTF))
        assert(not pcall(rex.match,"é",[[\C]]))
    "#);
}

#[test]
fn jit_requests_refresh_metadata_and_reject_unsafe_modes() {
    run(r#"
        local f = rex.flags()
        local r = rex.new("([a-z]+)")
        local before = r:patterninfo()
        local ok, err = r:jit_compile()
        if ok then
            assert(before.JITSIZE==0 and r:fullinfo().JITSIZE>0)
            assert(r:jit_compile(f.JIT_PARTIAL_HARD+f.JIT_PARTIAL_SOFT))
        else
            assert(type(err)=="string" and #err>0)
        end
        assert(r:match("123hello")=="hello")
        assert(r:match("123hello",1,f.NO_JIT)=="hello")
        local bad,why = r:jit_compile(256)
        assert(bad==false and type(why)=="string")
        assert(r:match("123hello")=="hello")
    "#);
}

#[test]
fn character_tables_survive_collection_and_lazy_binary_compilation() {
    run(r#"
        local t = rex.maketables()
        assert(type(t)=="userdata")
        local f = rex.flags()
        local r = rex.new("([[:alpha:]]+)",f.CASELESS,t)
        assert(rex.count("alpha beta", "[a-z]+",0,0,t)==2)
        assert(rex.find("abc","b",1,0,0,t)==2)
        assert(rex.match("abc","b",1,0,0,t)=="b")
        assert(rex.gsub("aa","a","z",nil,0,0,t)=="zz")
        local words = rex.gmatch("alpha beta","[a-z]+",0,0,t)
        local fields = rex.split("abc;def",";",0,0,t)
        t=nil
        collectgarbage()
        assert(words()=="alpha" and words()=="beta")
        assert(fields()=="abc" and fields()=="def")
        assert(r:match("123ABC")=="ABC")
        assert(r:match(string.char(255).."abc")=="abc")
        assert(rex.new("A","i","C"):match("a")=="a")
        assert(not pcall(rex.new,"a",0,{}))
        assert(not pcall(rex.new,"a",0,"invalid-locale"))
    "#);
}

// Each match read the whole subject again: over a minute for this one.
#[test]
fn a_loop_over_a_long_subject_does_not_check_it_again_for_each_match() {
    let start = std::time::Instant::now();
    run(r#"
        local rex = require("rex_pcre2")
        local text = string.rep("é ", 300000)
        local out, n = rex.gsub(text, "é", "e")
        assert(n==300000 and #out==600000)
        -- What was checked once is still checked.
        assert(not pcall(rex.find, "é", "x", 2))
        assert(not pcall(rex.find, "\255", "x", 1, "u"))
    "#);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(15),
        "{:?}",
        start.elapsed()
    );
}
