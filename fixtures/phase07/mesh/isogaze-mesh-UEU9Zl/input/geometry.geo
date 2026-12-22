SetFactory ( "OpenCASCADE" ) ;
Box ( 1 ) = { 0 , 0 , 0 , 1 , 1 , 1 } ;
Box ( 2 ) = { 1 , 0 , 0 , 1 , 1 , 1 } ;
Coherence ;
Physical Volume ( "left" ) = { 1 } ;
Physical Volume ( "right" ) = { 2 } ;
