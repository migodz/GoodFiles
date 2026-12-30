#pragma once
#include "build.h"
void sceneBridge(Scene&); void sceneRoad(Scene&); void sceneBeam(Scene&); void sceneBoats(Scene&); void sceneTree(Scene&);
void sceneWindmill(Scene&); void scenePoppy(Scene&); void sceneDaisy(Scene&); void sceneBird(Scene&);
inline bool buildScene(const std::string& k, Scene& s) {
  if (k == "bridge") sceneBridge(s); else if (k == "road") sceneRoad(s); else if (k == "beam") sceneBeam(s); else if (k == "boats") sceneBoats(s);
  else if (k == "tree") sceneTree(s); else if (k == "windmill") sceneWindmill(s); else if (k == "poppy") scenePoppy(s); else if (k == "daisy") sceneDaisy(s);
  else if (k == "bird") sceneBird(s); else return false;
  return true;
}
